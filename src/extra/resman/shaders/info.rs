use super::{dto::ShaderInfo, error::ShaderError};
use std::path::Path;

pub fn info_from_path(path: &Path) -> Result<ShaderInfo, ShaderError> {
    let meta = std::fs::metadata(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ShaderError::NotFound(format!("shader not found: {}", path.display()))
        } else {
            e.into()
        }
    })?;
    if !meta.is_file() && !meta.is_dir() {
        return Err(ShaderError::InvalidArgument(format!(
            "not a shader file or directory: {}",
            path.display()
        )));
    }
    let raw = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let enabled = !raw.ends_with(".disabled");
    let filename = raw.strip_suffix(".disabled").unwrap_or(raw).to_string();
    let size = if meta.is_file() {
        meta.len()
    } else {
        dir_size(path)?
    };
    Ok(ShaderInfo {
        path: path.to_path_buf(),
        filename,
        enabled,
        size,
        ..Default::default()
    })
}
fn dir_size(path: &Path) -> Result<u64, ShaderError> {
    let mut size = 0;
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let m = entry.metadata()?;
        size += if m.is_dir() {
            dir_size(&entry.path())?
        } else {
            m.len()
        };
    }
    Ok(size)
}
