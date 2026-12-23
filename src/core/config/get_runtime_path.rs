use musutils::fs::config::ConfigError;

use super::paths::{DEFAULT_RUNTIME_PATH, Paths};

/// `runtime_path` from `paths.json`, or the default if the config cannot be read.
/// Use [`try_get_runtime_path`] to see why.
pub fn get_runtime_path() -> String {
    try_get_runtime_path().unwrap_or_else(|_| DEFAULT_RUNTIME_PATH.to_string())
}

pub fn try_get_runtime_path() -> Result<String, ConfigError> {
    Ok(Paths::load()?.runtime)
}
