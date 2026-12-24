use super::{dto::ShaderInfo, error::ShaderError, info::info_from_path};
use std::path::{Path, PathBuf};
pub fn shaders_dir(game_path: &Path) -> PathBuf {
    game_path.join("shaderpacks")
}
pub fn scan_dir(dir: &Path) -> Result<Vec<ShaderInfo>, ShaderError> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let bare = name.strip_suffix(".disabled").unwrap_or(name);
        if path.is_dir() || (path.is_file() && bare.to_ascii_lowercase().ends_with(".zip")) {
            out.push(info_from_path(&path)?);
        }
    }
    out.sort_by_key(|i| i.filename.to_lowercase());
    Ok(out)
}
pub fn scan(game_path: &Path) -> Result<Vec<ShaderInfo>, ShaderError> {
    scan_dir(&shaders_dir(game_path))
}
