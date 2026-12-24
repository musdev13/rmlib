use super::{
    dto::ShaderInfo,
    error::ShaderError,
    info::info_from_path,
    source::{FallbackPolicy, Priority, Source},
};
use std::path::Path;
pub async fn info_priority(
    path: &Path,
    priority: &Priority,
    fallback: &FallbackPolicy,
) -> Result<Option<ShaderInfo>, ShaderError> {
    for source in priority.sources() {
        match source {
            Source::Local => {
                if let Ok(i) = info_from_path(path) {
                    return Ok(Some(i));
                }
            }
            Source::Modrinth => {
                if let Some(i) = try_modrinth(path).await {
                    return Ok(Some(i));
                }
            }
        }
    }
    match fallback {
        FallbackPolicy::Skip => Ok(None),
        FallbackPolicy::Placeholder => Ok(Some(info_from_path(path)?)),
    }
}
#[cfg(feature = "modrinth")]
async fn try_modrinth(path: &Path) -> Option<ShaderInfo> {
    if !path.is_file() {
        return None;
    }
    let hash = crate::extra::modrinth::hash::sha1_file(path).ok()?;
    let p = crate::extra::modrinth::project::get_project_by_hash(&hash)
        .await
        .ok()?;
    let mut i = info_from_path(path).ok()?;
    i.id = Some(p.slug);
    i.description = Some(p.description);
    Some(i)
}
#[cfg(not(feature = "modrinth"))]
async fn try_modrinth(_path: &Path) -> Option<ShaderInfo> {
    None
}
