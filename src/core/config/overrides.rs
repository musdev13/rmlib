//! Path overrides of the running process, over `paths.json`.

use std::path::PathBuf;
use std::sync::{PoisonError, RwLock};

/// Directories used instead of those in `paths.json`, which stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathOverrides {
    pub versions: Option<PathBuf>,
    pub libs: Option<PathBuf>,
    pub assets: Option<PathBuf>,
    pub auth: Option<PathBuf>,
    pub runtime: Option<PathBuf>,
    pub instances: Option<PathBuf>,
    pub servers: Option<PathBuf>,
}

static OVERRIDES: RwLock<PathOverrides> = RwLock::new(PathOverrides {
    versions: None,
    libs: None,
    assets: None,
    auth: None,
    runtime: None,
    instances: None,
    servers: None,
});

/// Replaces the overrides of the whole process; the default value removes them.
pub fn set_path_overrides(overrides: PathOverrides) {
    *OVERRIDES.write().unwrap_or_else(PoisonError::into_inner) = overrides;
}

pub fn path_overrides() -> PathOverrides {
    OVERRIDES
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}
