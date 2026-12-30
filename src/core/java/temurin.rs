use std::path::{Path, PathBuf};

use musutils::http::get_json_str;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::java_requirement::JavaRequirement;
use super::runtime_dir::{
    entry_path, forget_version, is_installed, link_stays_inside, write_version,
};
use crate::core::disk::check_space;
use crate::core::terminal::sanitize;
use crate::core::version::install::{InstallEvent, InstallStage};
use crate::core::version::{ErrorType, with_path};

pub(crate) async fn install(
    api_url: &str,
    os: &str,
    arch: &str,
    req: &JavaRequirement,
    dir: &Path,
    soft: bool,
    on_event: &(dyn Fn(InstallEvent) + Send + Sync),
) -> Result<(), ErrorType> {
    // Temurin has no Java 16, Minecraft 1.17 runs on 17
    let major = if req.major == 16 { 17 } else { req.major };
    let url = format!("{api_url}/{major}/hotspot?os={os}&architecture={arch}&image_type=jre");
    let releases: Value = serde_json::from_str(&get_json_str(url).await?)?;
    let release = releases.as_array().and_then(|r| r.first()).ok_or_else(|| {
        ErrorType::Java(format!(
            "Temurin has no Java {major} for {os} {arch}; set java_path"
        ))
    })?;
    let name = release
        .get("release_name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if soft && is_installed(dir, name) {
        eprintln!(
            "{}: Java {} is already installed",
            musutils::types::Status::Ok.as_colored_str(),
            sanitize(name)
        );
        return Ok(());
    }
    let package = release.pointer("/binary/package");
    let field = |key: &str| {
        package
            .and_then(|p| p.get(key))
            .and_then(Value::as_str)
            .ok_or_else(|| ErrorType::Java(format!("no {key} for Temurin {name}")))
    };
    let (link, checksum) = (field("link")?, field("checksum")?);

    if let Some(size) = package.and_then(|p| p["size"].as_u64()) {
        check_space(dir, size)?;
    }
    let bytes = download_archive(link, dir).await?;
    on_event(InstallEvent::Progress {
        stage: InstallStage::Java,
        done: 1,
        total: 1,
        errors: 0,
    });
    let actual: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !actual.eq_ignore_ascii_case(checksum) {
        return Err(ErrorType::Java(format!("SHA-256 mismatch for {link}")));
    }
    forget_version(dir);
    // Unpacking takes a second or two, too long for a runtime thread
    let target = dir.to_path_buf();
    let zip_archive = link
        .split('?')
        .next()
        .is_some_and(|path| path.ends_with(".zip"));
    tokio::task::spawn_blocking(move || {
        if zip_archive {
            extract_zip(&bytes, &target)
        } else {
            extract_tar_gz(&bytes, &target)
        }
    })
    .await
    .map_err(|e| ErrorType::Java(format!("unpacking Temurin {name} failed: {e}")))??;
    write_version(dir, name)
}

// Through a file, so that a slow link is not cut off by a total time limit
async fn download_archive(link: &str, dir: &Path) -> Result<Vec<u8>, ErrorType> {
    let parent = dir.parent().unwrap_or_else(|| Path::new("."));
    musutils::fs::create_dir_all(parent).map_err(with_path(parent))?;
    let temp = tempfile::tempdir_in(parent).map_err(with_path(parent))?;
    let archive = temp.path().join("runtime-archive");
    crate::core::download::to_file(link.to_string(), archive.clone(), None).await?;
    std::fs::read(&archive).map_err(with_path(&archive))
}

fn extract_zip(bytes: &[u8], dir: &Path) -> Result<(), ErrorType> {
    let reader = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| ErrorType::Java(e.to_string()))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| ErrorType::Java(e.to_string()))?;
        let entry_name = entry
            .name()
            .map_err(|error| ErrorType::Java(error.to_string()))?;
        let path = PathBuf::from(entry_name.as_ref());
        let rest: PathBuf = path.components().skip(1).collect();
        if rest.as_os_str().is_empty() {
            continue;
        }
        let dest = entry_path(dir, &rest).ok_or_else(|| {
            ErrorType::Java(format!("unsafe path in the archive: {}", path.display()))
        })?;
        if entry.is_dir() {
            musutils::fs::create_dir_all(&dest).map_err(with_path(&dest))?;
            continue;
        }
        if entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err(ErrorType::Java(format!(
                "unsupported link in the archive: {}",
                path.display()
            )));
        }
        if let Some(parent) = dest.parent() {
            musutils::fs::create_dir_all(parent).map_err(with_path(parent))?;
        }
        let mut output = std::fs::File::create(&dest).map_err(with_path(&dest))?;
        std::io::copy(&mut entry, &mut output).map_err(with_path(&dest))?;
        #[cfg(unix)]
        if entry.unix_mode().is_some_and(|mode| mode & 0o111 != 0) {
            use std::os::unix::fs::PermissionsExt;
            output
                .set_permissions(std::fs::Permissions::from_mode(0o755))
                .map_err(with_path(&dest))?;
        }
    }
    Ok(())
}

// The archive holds one top directory, e.g. jdk-21.0.5+11-jre/, which is dropped
pub(crate) fn extract_tar_gz(bytes: &[u8], dir: &Path) -> Result<(), ErrorType> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    for entry in archive.entries().map_err(with_path(dir))? {
        let mut entry = entry.map_err(with_path(dir))?;
        let path = entry.path().map_err(with_path(dir))?.into_owned();
        let rest: PathBuf = path.components().skip(1).collect();
        if rest.as_os_str().is_empty() {
            continue;
        }
        let dest = entry_path(dir, &rest).ok_or_else(|| {
            ErrorType::Java(format!("unsafe path in the archive: {}", path.display()))
        })?;
        let kind = entry.header().entry_type();
        // Hard link targets are archive paths with the top directory, so they are not remapped
        let safe = if kind.is_hard_link() {
            false
        } else if kind.is_symlink() {
            let target = entry.link_name().map_err(with_path(&dest))?;
            target.is_some_and(|t| link_stays_inside(&rest, &t))
        } else {
            true
        };
        if !safe {
            return Err(ErrorType::Java(format!(
                "unsupported link in the archive: {}",
                path.display()
            )));
        }
        if let Some(parent) = dest.parent() {
            musutils::fs::create_dir_all(parent).map_err(with_path(parent))?;
        }
        entry.unpack(&dest).map_err(with_path(&dest))?;
    }
    Ok(())
}
