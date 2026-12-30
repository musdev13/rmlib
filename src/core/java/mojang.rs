use std::path::{Path, PathBuf};

use musutils::http::get_json_str;
use serde_json::Value;

use super::java_requirement::JavaRequirement;
use super::runtime_dir::{
    MANIFEST_FILE, entry_path, forget_version, is_installed, link_stays_inside, path_outside_links,
    remove_abandoned_parts, safe_join, write_version,
};
use crate::core::download::{Job, batch, check_jobs, count_failures};
use crate::core::terminal::sanitize;
use crate::core::version::install::{InstallEvent, InstallStage, sha1_file};
use crate::core::version::{ErrorType, with_path};

struct RuntimeFile {
    path: PathBuf,
    url: String,
    sha1: Option<String>,
    size: Option<u64>,
}

impl RuntimeFile {
    fn new(path: PathBuf, name: &str, entry: &Value) -> Result<Self, ErrorType> {
        let raw = entry.pointer("/downloads/raw");
        let field = |key: &str| {
            raw.and_then(|r| r.get(key))
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        Ok(Self {
            path,
            url: field("url")
                .ok_or_else(|| ErrorType::Java(format!("no download url for {name}")))?,
            sha1: field("sha1"),
            size: raw.and_then(|r| r.get("size")).and_then(Value::as_u64),
        })
    }

    fn is_intact(&self) -> bool {
        let size = std::fs::metadata(&self.path).map(|m| m.len());
        size.is_ok_and(|actual| self.size.is_none_or(|size| size == actual))
            && self.sha1.as_deref().is_some_and(|sha1| {
                sha1_file(&self.path).is_ok_and(|actual| actual.eq_ignore_ascii_case(sha1))
            })
    }
}

pub(crate) fn check_files(dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut missing, mut corrupt) = (Vec::new(), Vec::new());
    let path = dir.join(MANIFEST_FILE);
    let Ok(text) = std::fs::read(&path) else {
        return (missing, corrupt);
    };
    let manifest: Value = serde_json::from_slice(&text).unwrap_or_default();
    let Some(files) = manifest.get("files").and_then(Value::as_object) else {
        return (missing, vec![path]);
    };
    for (name, entry) in files {
        if entry.get("type").and_then(Value::as_str) != Some("file") {
            continue;
        }
        let file = safe_join(dir, name).map(|path| RuntimeFile::new(path, name, entry));
        let Some(Ok(file)) = file else {
            corrupt.push(path.clone());
            continue;
        };
        if !file.path.is_file() {
            missing.push(file.path);
        } else if !file.is_intact() {
            corrupt.push(file.path);
        }
    }
    (missing, corrupt)
}

pub(crate) async fn install(
    runtimes_url: &str,
    platforms: &[&str],
    req: &JavaRequirement,
    dir: &Path,
    soft: bool,
    max_concurrent: usize,
    on_event: &(dyn Fn(InstallEvent) + Send + Sync),
) -> Result<(), ErrorType> {
    let runtimes: Value = serde_json::from_str(&get_json_str(runtimes_url).await?)?;
    let entry = platforms
        .iter()
        .find_map(|p| runtimes.get(*p)?.get(&req.component)?.as_array()?.first())
        .ok_or_else(|| {
            ErrorType::Java(format!(
                "Mojang has no {} for this platform; set java_path",
                req.component
            ))
        })?;
    let version = entry
        .pointer("/version/name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if soft && is_installed(dir, version) {
        eprintln!(
            "{}: Java {} is already installed",
            musutils::types::Status::Ok.as_colored_str(),
            sanitize(version)
        );
        remove_abandoned_parts(dir);
        return Ok(());
    }
    let manifest_url = entry
        .pointer("/manifest/url")
        .and_then(Value::as_str)
        .ok_or_else(|| ErrorType::Java(format!("no manifest url for {}", req.component)))?;
    let manifest_text = get_json_str(manifest_url).await?;
    let manifest: Value = serde_json::from_str(&manifest_text)?;
    let files = manifest
        .get("files")
        .and_then(Value::as_object)
        .ok_or_else(|| ErrorType::Java(format!("no files in the manifest of {}", req.component)))?;

    let mut wanted = Vec::new();
    let mut executables = Vec::new();
    let mut links = Vec::new();
    for (name, file) in files {
        let kind = file.get("type").and_then(Value::as_str);
        // Links are compared in `finish_unix_files`
        let path = if kind == Some("link") {
            path_outside_links(dir, name)
        } else {
            entry_path(dir, name)
        }
        .ok_or_else(|| unsafe_path(name))?;
        match kind {
            Some("directory") => musutils::fs::create_dir_all(&path).map_err(with_path(&path))?,
            Some("file") => {
                if file.get("executable").and_then(Value::as_bool) == Some(true) {
                    executables.push(path.clone());
                }
                wanted.push(RuntimeFile::new(path, name, file)?);
            }
            Some("link") => {
                if let Some(target) = file.get("target").and_then(Value::as_str) {
                    if !link_stays_inside(Path::new(name), Path::new(target)) {
                        return Err(ErrorType::Java(format!(
                            "unsafe link in the runtime manifest: {name}"
                        )));
                    }
                    links.push((name.as_str(), target));
                }
            }
            _ => {}
        }
    }

    let changed = tokio::task::spawn_blocking(move || {
        wanted.retain(|file| !file.is_intact());
        wanted
    })
    .await
    .map_err(|e| ErrorType::Java(format!("checking Java {version} failed: {e}")))?;
    let jobs: Vec<Job> = changed
        .into_iter()
        .map(|file| Job {
            url: file.url,
            path: file.path,
            sha1: file.sha1,
            size: file.size,
        })
        .collect();
    if !jobs.is_empty() {
        // Without space the installed version stays usable
        check_jobs(&jobs)?;
        forget_version(dir);
    }

    let on_progress = |done, total, errors| {
        on_event(InstallEvent::Progress {
            stage: InstallStage::Java,
            done,
            total,
            errors,
        })
    };
    if let Err(errors) = batch(jobs, max_concurrent, on_progress).await {
        let failed = count_failures(errors)?;
        return Err(ErrorType::Java(format!(
            "{failed} runtime file(s) failed to download; rerun install to retry"
        )));
    }
    remove_abandoned_parts(dir);
    finish_unix_files(dir, &executables, &links)?;
    let manifest_path = dir.join(MANIFEST_FILE);
    musutils::fs::write_atomic(&manifest_path, &manifest_text)
        .map_err(with_path(&manifest_path))?;
    write_version(dir, version)
}

fn unsafe_path(name: &str) -> ErrorType {
    ErrorType::Java(format!("unsafe path in the runtime manifest: {name}"))
}

#[cfg(unix)]
fn finish_unix_files(
    dir: &Path,
    executables: &[PathBuf],
    links: &[(&str, &str)],
) -> Result<(), ErrorType> {
    use std::os::unix::fs::PermissionsExt;

    for path in executables {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(with_path(path))?;
    }
    for (name, target) in links {
        // Checked again: this path can go through a link made just now
        let path = path_outside_links(dir, name).ok_or_else(|| unsafe_path(name))?;
        if std::fs::read_link(&path).is_ok_and(|old| old == Path::new(target)) {
            continue;
        }
        let _ = std::fs::remove_file(&path);
        if let Some(parent) = path.parent() {
            musutils::fs::create_dir_all(parent).map_err(with_path(parent))?;
        }
        std::os::unix::fs::symlink(target, &path).map_err(with_path(&path))?;
    }
    Ok(())
}

// Windows builds have no links, and files there need no executable bit
#[cfg(not(unix))]
fn finish_unix_files(_: &Path, _: &[PathBuf], _: &[(&str, &str)]) -> Result<(), ErrorType> {
    Ok(())
}
