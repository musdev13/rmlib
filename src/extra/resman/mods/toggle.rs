pub use super::super::toggle::is_enabled;
use super::error::ModError;
use std::path::{Path, PathBuf};
pub fn enable(path: &Path) -> Result<PathBuf, ModError> {
    Ok(super::super::toggle::enable(path)?)
}
pub fn disable(path: &Path) -> Result<PathBuf, ModError> {
    Ok(super::super::toggle::disable(path)?)
}
pub fn toggle(path: &Path) -> Result<(PathBuf, bool), ModError> {
    Ok(super::super::toggle::toggle(path)?)
}
