use super::{
    dto::ShaderInfo,
    error::ShaderError,
    info_priority::info_priority,
    source::{FallbackPolicy, Priority},
};
use std::path::Path;
pub async fn scan_priority_dir(
    dir: &Path,
    priority: &Priority,
    fallback: &FallbackPolicy,
) -> Result<Vec<ShaderInfo>, ShaderError> {
    let local = super::scan::scan_dir(dir)?;
    let mut out = Vec::new();
    for i in local {
        if let Some(x) = info_priority(&i.path, priority, fallback).await? {
            out.push(x);
        }
    }
    Ok(out)
}
pub async fn scan_priority(
    game_path: &Path,
    priority: &Priority,
    fallback: &FallbackPolicy,
) -> Result<Vec<ShaderInfo>, ShaderError> {
    scan_priority_dir(&super::scan::shaders_dir(game_path), priority, fallback).await
}
