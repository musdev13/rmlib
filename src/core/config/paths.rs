use std::path::PathBuf;
use std::sync::LazyLock;

use serde_json::{Value, json};

use musutils::fs::config::{Config, ConfigError};

use super::overrides::path_overrides;

const DEFAULT_AUTH_PATH: &str = "~/rml/auth";
pub(crate) const DEFAULT_RUNTIME_PATH: &str = "~/rml/runtime";
pub(crate) const DEFAULT_INSTANCES_PATH: &str = "~/rml/instances";
pub(crate) const DEFAULT_SERVERS_PATH: &str = "~/rml/servers";

pub static DEFAULT_PATHS_CONFIG: LazyLock<Value> = LazyLock::new(|| {
    json!({
        "versions_path": "~/rml/versions",
        "assets_path": "~/rml/assets",
        "libs_path": "~/rml/libs",
        "auth_path": DEFAULT_AUTH_PATH,
        "runtime_path": DEFAULT_RUNTIME_PATH,
        "instances_path": DEFAULT_INSTANCES_PATH,
        "servers_path": DEFAULT_SERVERS_PATH
    })
});

pub(crate) const APP_NAME: &str = "rml";
pub(crate) const FILE_NAME: &str = "paths.json";

/// A key that `paths.json` may lack, or its default if the file or the key is absent.
pub(super) fn optional_path(key: &str, default: &str) -> Result<String, ConfigError> {
    let cfg = match Config::load(APP_NAME, FILE_NAME) {
        Ok(cfg) => cfg,
        Err(ConfigError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(default.to_string());
        }
        Err(e) => return Err(e),
    };
    match cfg.get_as::<String>(key) {
        Ok(path) => Ok(path),
        Err(ConfigError::KeyNotFound(_)) => Ok(default.to_string()),
        Err(e) => Err(e),
    }
}

const REQUIRED_KEYS: [&str; 5] = [
    "versions_path",
    "libs_path",
    "assets_path",
    "auth_path",
    "runtime_path",
];

#[derive(Debug, Clone)]
pub struct Paths {
    pub versions: String,
    pub libs: String,
    pub assets: String,
    pub auth: String,
    pub runtime: String,
}

impl Paths {
    /// The directories of `paths.json` with the [`PathOverrides`](super::PathOverrides).
    pub fn load() -> Result<Self, ConfigError> {
        let mut paths = Self::configured()?;
        let overrides = path_overrides();
        for (value, replacement) in [
            (&mut paths.versions, overrides.versions),
            (&mut paths.libs, overrides.libs),
            (&mut paths.assets, overrides.assets),
            (&mut paths.auth, overrides.auth),
            (&mut paths.runtime, overrides.runtime),
        ] {
            if let Some(replacement) = replacement {
                *value = replacement.to_string_lossy().into_owned();
            }
        }
        Ok(paths)
    }

    /// The directories of `paths.json` alone.
    pub fn configured() -> Result<Self, ConfigError> {
        let cfg = match Config::load(APP_NAME, FILE_NAME) {
            Ok(c) => c,
            Err(ConfigError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    versions: "~/rml/versions".into(),
                    libs: "~/rml/libs".into(),
                    assets: "~/rml/assets".into(),
                    auth: DEFAULT_AUTH_PATH.into(),
                    runtime: DEFAULT_RUNTIME_PATH.into(),
                });
            }
            Err(e) => return Err(e),
        };
        let optional = |key: &str, default: &str| match cfg.get_as::<String>(key) {
            Ok(v) => Ok(v),
            Err(ConfigError::KeyNotFound(_)) => Ok(default.to_string()),
            Err(e) => Err(e),
        };
        let auth = optional("auth_path", DEFAULT_AUTH_PATH)?;
        let runtime = optional("runtime_path", DEFAULT_RUNTIME_PATH)?;
        Ok(Self {
            versions: cfg.get_as::<String>("versions_path")?,
            libs: cfg.get_as::<String>("libs_path")?,
            assets: cfg.get_as::<String>("assets_path")?,
            auth,
            runtime,
        })
    }

    pub fn init(force: bool) -> Result<(), ConfigError> {
        let default =
            serde_json::to_string_pretty(&*DEFAULT_PATHS_CONFIG).map_err(ConfigError::Parse)?;
        if force {
            musutils::fs::config::rewrite(APP_NAME, FILE_NAME, &default)?;
            return Ok(());
        }
        let mut cfg = Config::load_or_create(APP_NAME, FILE_NAME, &default)?;
        let mut changed = false;
        for key in REQUIRED_KEYS {
            match cfg.get_as::<String>(key) {
                Ok(_) => {}
                Err(ConfigError::KeyNotFound(_)) => {
                    let value = DEFAULT_PATHS_CONFIG
                        .get(key)
                        .cloned()
                        .ok_or_else(|| ConfigError::KeyNotFound(key.to_string()))?;
                    cfg.set(key, value)?;
                    changed = true;
                }
                Err(e) => return Err(e),
            }
        }
        if changed {
            cfg.save()?;
        }
        Ok(())
    }

    pub fn versions_pathbuf(&self) -> PathBuf {
        musutils::fs::expand(&self.versions)
    }

    pub fn libs_pathbuf(&self) -> PathBuf {
        musutils::fs::expand(&self.libs)
    }

    pub fn assets_pathbuf(&self) -> PathBuf {
        musutils::fs::expand(&self.assets)
    }

    pub fn auth_pathbuf(&self) -> PathBuf {
        musutils::fs::expand(&self.auth)
    }

    pub fn runtime_pathbuf(&self) -> PathBuf {
        musutils::fs::expand(&self.runtime)
    }
}
