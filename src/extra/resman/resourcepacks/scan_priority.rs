use std::path::Path;

use super::dto::ResourcepackInfo;
use super::error::RpError;
use super::source::{FallbackPolicy, Priority};

pub async fn scan_priority_dir(
    dir: &Path,
    priority: &Priority,
    fallback: &FallbackPolicy,
) -> Result<Vec<ResourcepackInfo>, RpError> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if !(name.ends_with(".zip") || name.ends_with(".zip.disabled")) {
            continue;
        }
        paths.push(path);
    }
    let paths: Vec<&Path> = paths.iter().map(|path| path.as_path()).collect();
    let found = super::info_priority::infos_priority(&paths, priority, fallback).await?;
    let mut out: Vec<_> = found.into_iter().flatten().collect();
    out.sort_by_key(|a| a.filename.to_lowercase());
    Ok(out)
}

pub async fn scan_priority(
    game_path: &Path,
    priority: &Priority,
    fallback: &FallbackPolicy,
) -> Result<Vec<ResourcepackInfo>, RpError> {
    let dir = super::scan::resourcepacks_dir(game_path);
    scan_priority_dir(&dir, priority, fallback).await
}
