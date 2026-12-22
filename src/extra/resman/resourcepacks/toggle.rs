pub use super::super::toggle::is_enabled;
use super::error::RpError;
use std::path::{Path, PathBuf};
pub fn enable(path: &Path) -> Result<PathBuf, RpError> {
    Ok(super::super::toggle::enable(path)?)
}
pub fn disable(path: &Path) -> Result<PathBuf, RpError> {
    Ok(super::super::toggle::disable(path)?)
}
pub fn toggle(path: &Path) -> Result<(PathBuf, bool), RpError> {
    Ok(super::super::toggle::toggle(path)?)
}
