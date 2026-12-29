use super::{
    dto::ShaderInfo,
    error::ShaderError,
    info_priority::infos_priority,
    source::{FallbackPolicy, Priority},
};
use std::path::Path;
pub async fn scan_priority_dir(
    dir: &Path,
    priority: &Priority,
    fallback: &FallbackPolicy,
) -> Result<Vec<ShaderInfo>, ShaderError> {
    let local = super::scan::scan_dir(dir)?;
    let paths: Vec<&Path> = local.iter().map(|i| i.path.as_path()).collect();
    let found = infos_priority(&paths, priority, fallback).await?;
    Ok(found.into_iter().flatten().collect())
}
pub async fn scan_priority(
    game_path: &Path,
    priority: &Priority,
    fallback: &FallbackPolicy,
) -> Result<Vec<ShaderInfo>, ShaderError> {
    scan_priority_dir(&super::scan::shaders_dir(game_path), priority, fallback).await
}
