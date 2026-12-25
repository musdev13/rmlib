use musutils::fs::config::{Config, ConfigError};

use super::paths::{APP_NAME, DEFAULT_PATHS_CONFIG, FILE_NAME};

/// The keys of `paths.json`.
pub const PATH_KEYS: [&str; 7] = [
    "versions_path",
    "assets_path",
    "libs_path",
    "auth_path",
    "runtime_path",
    "instances_path",
    "servers_path",
];

/// Writes one of [`PATH_KEYS`] to `paths.json`; `None` puts its default back.
/// The file is created with the defaults if absent, and its other keys are kept.
pub fn set_path(key: &str, value: Option<&str>) -> Result<(), ConfigError> {
    // Before the file is touched
    if !PATH_KEYS.contains(&key) {
        return Err(ConfigError::InvalidKeyPath(key.to_string()));
    }
    if value.is_some_and(|value| value.trim().is_empty()) {
        return Err(ConfigError::TypeMismatch {
            key: key.to_string(),
            expected: "a non-empty path",
        });
    }
    let default =
        serde_json::to_string_pretty(&*DEFAULT_PATHS_CONFIG).map_err(ConfigError::Parse)?;
    let mut cfg = Config::load_or_create(APP_NAME, FILE_NAME, &default)?;
    // `Config::set` would replace anything else with an empty object
    if !cfg.as_value().is_object() {
        return Err(ConfigError::TypeMismatch {
            key: key.to_string(),
            expected: "a JSON object in paths.json",
        });
    }
    let value = match value {
        Some(value) => value.into(),
        None => DEFAULT_PATHS_CONFIG[key].clone(),
    };
    cfg.set(key, value)?;
    cfg.save()
}
