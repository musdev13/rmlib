use std::path::PathBuf;

use super::error::ModError;

pub fn icons_dir() -> PathBuf {
    musutils::fs::config::config_dir("rml").join("icons/mods")
}

pub fn save_icon(id: &str, bytes: &[u8]) -> Result<PathBuf, ModError> {
    let dir = icons_dir();
    std::fs::create_dir_all(&dir)?;
    let safe = id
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
