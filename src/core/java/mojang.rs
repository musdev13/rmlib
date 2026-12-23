use std::path::{Path, PathBuf};

use musutils::http::get_json_str;
use serde_json::Value;

use super::java_requirement::JavaRequirement;
use super::runtime_dir::{
    VERSION_FILE, entry_path, forget_version, is_installed, link_stays_inside, write_version,
};
use crate::core::download::{Job, batch};
use crate::core::version::install::{InstallEvent, InstallStage};
use crate::core::version::{ErrorType, with_path};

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
        super::report(format!(
            "{}: Java {} is already installed",
            musutils::types::Status::Ok.as_colored_str(),
            version
        ));
        return Ok(());
    }
    let manifest_url = entry
        .pointer("/manifest/url")
        .and_then(Value::as_str)
        .ok_or_else(|| ErrorType::Java(format!("no manifest url for {}", req.component)))?;
    let manifest: Value = serde_json::from_str(&get_json_str(manifest_url).await?)?;
    let files = manifest
        .get("files")
        .and_then(Value::as_object)
        .ok_or_else(|| ErrorType::Java(format!("no files in the manifest of {}", req.component)))?;

    // Without a version file the directory is a failed install of this same runtime, so its files
    // can be kept; after another version they could be stale
    let keep_existing = soft && !dir.join(VERSION_FILE).exists();
    forget_version(dir);

    let mut jobs = Vec::new();
    let mut executables = Vec::new();
    let mut links = Vec::new();
    for (name, file) in files {
        let path = entry_path(dir, name).ok_or_else(|| unsafe_path(name))?;
        match file.get("type").and_then(Value::as_str) {
            Some("directory") => musutils::fs::create_dir_all(&path).map_err(with_path(&path))?,
            Some("file") => {
                let raw = file.pointer("/downloads/raw");
                let url = raw
                    .and_then(|r| r.get("url"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| ErrorType::Java(format!("no download url for {name}")))?;
                let sha1 = raw
                    .and_then(|r| r.get("sha1"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                if file.get("executable").and_then(Value::as_bool) == Some(true) {
                    executables.push(path.clone());
                }
                let size = raw.and_then(|r| r.get("size")).and_then(Value::as_u64);
                // An interrupted download can leave a cut-off file behind
                let whole =
                    size.is_some_and(|s| std::fs::metadata(&path).is_ok_and(|m| m.len() == s));
                if keep_existing && whole {
                    continue;
                }
                jobs.push(Job {
                    url: url.to_string(),
                    path,
                    sha1,
                });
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

    let on_progress = |done, total, errors| {
        on_event(InstallEvent::Progress {
            stage: InstallStage::Java,
            done,
            total,
            errors,
        })
    };
    if let Err(errors) = batch(jobs, max_concurrent, on_progress).await {
        return Err(ErrorType::Java(format!(
            "{} runtime file(s) failed to download; rerun install to retry",
            errors.len()
        )));
    }
    finish_unix_files(dir, &executables, &links)?;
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
        let path = entry_path(dir, name).ok_or_else(|| unsafe_path(name))?;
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
