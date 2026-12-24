use super::error::ShaderError;
use std::path::{Path, PathBuf};
pub fn is_enabled(path: &Path) -> bool {
    !path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .ends_with(".disabled")
}
fn renamed(path: &Path, enabled: bool) -> Result<PathBuf, ShaderError> {
    if !path.exists() {
        return Err(ShaderError::NotFound(format!(
            "shader not found: {}",
            path.display()
        )));
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| ShaderError::InvalidArgument("path has no filename".into()))?;
    let next = if enabled {
        name.strip_suffix(".disabled").unwrap_or(name).to_string()
    } else if name.ends_with(".disabled") {
        name.to_string()
    } else {
        format!("{name}.disabled")
    };
    let dest = path.with_file_name(next);
    if dest != path && dest.exists() {
        return Err(ShaderError::Io(std::io::ErrorKind::AlreadyExists.into()));
    }
    if dest != path {
        std::fs::rename(path, &dest)?;
    }
    Ok(dest)
}
pub fn enable(path: &Path) -> Result<PathBuf, ShaderError> {
    renamed(path, true)
}
pub fn disable(path: &Path) -> Result<PathBuf, ShaderError> {
    renamed(path, false)
}
pub fn toggle(path: &Path) -> Result<(PathBuf, bool), ShaderError> {
    let enabled = !is_enabled(path);
    let p = renamed(path, enabled)?;
    Ok((p, enabled))
}
