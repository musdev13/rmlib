use std::path::PathBuf;

use super::error::RpError;

pub fn icons_dir() -> PathBuf {
    musutils::fs::config::config_dir("rml").join("icons/resourcepacks")
}

pub fn save_icon(key: &str, bytes: &[u8]) -> Result<PathBuf, RpError> {
    let dir = icons_dir();
    std::fs::create_dir_all(&dir)?;
    let safe = key
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>();
    let path = dir.join(format!("{safe}.png"));
    if std::fs::read(&path).as_deref().ok() != Some(bytes) {
        musutils::fs::write_atomic(&path, bytes)?;
    }
    Ok(path)
}
