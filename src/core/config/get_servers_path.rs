use musutils::fs::config::ConfigError;

use super::overrides::path_overrides;
use super::paths::{DEFAULT_SERVERS_PATH, optional_path};

/// The servers directory: the override, else [`configured_servers_path`].
pub fn get_servers_path() -> Result<String, ConfigError> {
    match path_overrides().servers {
        Some(path) => Ok(path.to_string_lossy().into_owned()),
        None => configured_servers_path(),
    }
}

/// `servers_path` from `paths.json`, or `~/rml/servers` if the file or the key is absent.
pub fn configured_servers_path() -> Result<String, ConfigError> {
    optional_path("servers_path", DEFAULT_SERVERS_PATH)
}
