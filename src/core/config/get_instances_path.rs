use musutils::fs::config::ConfigError;

use super::overrides::path_overrides;
use super::paths::{DEFAULT_INSTANCES_PATH, optional_path};

/// The instances directory: the override, else [`configured_instances_path`].
pub fn get_instances_path() -> Result<String, ConfigError> {
    match path_overrides().instances {
        Some(path) => Ok(path.to_string_lossy().into_owned()),
        None => configured_instances_path(),
    }
}

/// `instances_path` from `paths.json`, or `~/rml/instances` if the file or the key is absent.
pub fn configured_instances_path() -> Result<String, ConfigError> {
    optional_path("instances_path", DEFAULT_INSTANCES_PATH)
}
