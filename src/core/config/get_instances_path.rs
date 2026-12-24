use musutils::fs::config::{Config, ConfigError};

use super::overrides::path_overrides;
use super::paths::{APP_NAME, DEFAULT_INSTANCES_PATH, FILE_NAME};

/// The instances directory: the override, else [`configured_instances_path`].
pub fn get_instances_path() -> Result<String, ConfigError> {
    match path_overrides().instances {
        Some(path) => Ok(path.to_string_lossy().into_owned()),
        None => configured_instances_path(),
    }
}

/// `instances_path` from `paths.json`, or `~/rml/instances` if the file or the key is absent.
pub fn configured_instances_path() -> Result<String, ConfigError> {
    let cfg = match Config::load(APP_NAME, FILE_NAME) {
        Ok(cfg) => cfg,
        Err(ConfigError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(DEFAULT_INSTANCES_PATH.to_string());
        }
        Err(e) => return Err(e),
    };
    match cfg.get_as::<String>("instances_path") {
        Ok(path) => Ok(path),
        Err(ConfigError::KeyNotFound(_)) => Ok(DEFAULT_INSTANCES_PATH.to_string()),
        Err(e) => Err(e),
    }
}
