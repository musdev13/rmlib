//! Per-instance launch settings stored as the optional keys `wrapper`, `env` and
//! `window` of `rml.json`, next to the fields of `InstanceConfig`.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value, json};

use super::error::InstanceError;
use super::store::Instances;
use crate::core::run::{LaunchExtras, Resolution, is_env_name, split_args};
#[cfg(feature = "ingame")]
use crate::extra::ingame::{MenuSettings, load_instance_settings, save_instance_settings};
use crate::extra::profiles::DEFAULT_INSTANCE_FILE;

const WRAPPER: &str = "wrapper";
const ENV: &str = "env";
const WINDOW: &str = "window";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchSettings {
    /// A command line put before Java, such as `gamemoderun mangohud`.
    pub wrapper: Option<String>,
    /// Variables added to the environment of the game.
    pub env: BTreeMap<String, String>,
    /// Initial window size.
    pub window: Option<Resolution>,
}

impl LaunchSettings {
    fn check(&self) -> Result<(), InstanceError> {
        if let Some(wrapper) = &self.wrapper {
            let words = split_args(wrapper)
                .map_err(|e| InstanceError::InvalidSettings(format!("invalid wrapper: {e}")))?;
            // Stored settings are used from any directory
            if words.first().is_some_and(|program| {
                let path = Path::new(program);
                program.contains(std::path::is_separator)
                    && !path.is_absolute()
                    && !path.starts_with("~")
            }) {
                return Err(InstanceError::InvalidSettings(
                    "give the wrapper as a command on PATH or an absolute path".into(),
                ));
            }
        }
        if let Some((name, _)) = self
            .env
            .iter()
            .find(|(name, value)| !is_env_name(name) || value.contains('\0'))
        {
            return Err(InstanceError::InvalidSettings(format!(
                "invalid environment variable: {name:?}"
            )));
        }
        if self
            .window
            .is_some_and(|size| size.width == 0 || size.height == 0)
        {
            return Err(InstanceError::InvalidSettings(
                "window width and height must be above zero".into(),
            ));
        }
        Ok(())
    }

    /// Completes `extras`: what they already say wins over what is stored.
    pub fn apply(&self, extras: &mut LaunchExtras) -> Result<(), InstanceError> {
        self.check()?;
        if extras.wrapper.is_none()
            && let Some(wrapper) = &self.wrapper
        {
            let words = split_args(wrapper)
                .map_err(|e| InstanceError::InvalidSettings(format!("invalid wrapper: {e}")))?;
            extras.wrapper = Some(words);
        }
        let own = std::mem::take(&mut extras.env);
        extras.env = self.env.clone().into_iter().chain(own).collect();
        extras.resolution = extras.resolution.or(self.window);
        Ok(())
    }
}

fn read(path: &Path) -> Result<Map<String, Value>, InstanceError> {
    let text = std::fs::read_to_string(path).map_err(InstanceError::io(path))?;
    serde_json::from_str(&text).map_err(|source| InstanceError::Json {
        path: path.to_path_buf(),
        source,
    })
}

/// The settings stored in the `rml.json` file at `path`.
pub fn load_launch_settings(path: &Path) -> Result<LaunchSettings, InstanceError> {
    let object = read(path)?;
    let invalid = |key: &str| InstanceError::InvalidSettings(format!("invalid {key} in rml.json"));
    let value = |key: &str| object.get(key).filter(|v| !v.is_null());
    let wrapper = value(WRAPPER)
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .ok_or_else(|| invalid(WRAPPER))
        })
        .transpose()?;
    let env = value(ENV)
        .map(|v| {
            serde_json::from_value::<BTreeMap<String, String>>(v.clone()).map_err(|_| invalid(ENV))
        })
        .transpose()?
        .unwrap_or_default();
    let window = value(WINDOW)
        .map(|v| {
            let side = |key: &str| v[key].as_u64().and_then(|n| u32::try_from(n).ok());
            side("width")
                .zip(side("height"))
                .map(|(width, height)| Resolution { width, height })
                .ok_or_else(|| invalid(WINDOW))
        })
        .transpose()?;
    let settings = LaunchSettings {
        wrapper,
        env,
        window,
    };
    settings.check()?;
    Ok(settings)
}

/// Stores the settings in the `rml.json` of `dir`, keeping its other keys.
pub(super) fn write_settings(dir: &Path, settings: &LaunchSettings) -> Result<(), InstanceError> {
    settings.check()?;
    let path = dir.join(DEFAULT_INSTANCE_FILE);
    let mut object = read(&path)?;
    let env = (!settings.env.is_empty()).then(|| json!(settings.env));
    let window = settings
        .window
        .map(|size| json!({"width": size.width, "height": size.height}));
    for (key, value) in [
        (WRAPPER, settings.wrapper.as_ref().map(|w| json!(w))),
        (ENV, env),
        (WINDOW, window),
    ] {
        match value {
            Some(value) => object.insert(key.into(), value),
            None => object.remove(key),
        };
    }
    let text = serde_json::to_string_pretty(&object).map_err(|source| InstanceError::Json {
        path: path.clone(),
        source,
    })?;
    musutils::fs::write_atomic(&path, text).map_err(InstanceError::io(&path))
}

impl Instances {
    pub fn launch_settings(&self, name: &str) -> Result<LaunchSettings, InstanceError> {
        load_launch_settings(&self.get(name)?.dir.join(DEFAULT_INSTANCE_FILE))
    }

    pub fn set_launch_settings(
        &self,
        name: &str,
        settings: &LaunchSettings,
    ) -> Result<(), InstanceError> {
        write_settings(&self.get(name)?.dir, settings)
    }

    /// The settings of the in-game menu stored for this instance alone.
    #[cfg(feature = "ingame")]
    pub fn menu_settings(&self, name: &str) -> Result<MenuSettings, InstanceError> {
        let file = self.get(name)?.dir.join(DEFAULT_INSTANCE_FILE);
        load_instance_settings(&file).map_err(InstanceError::InvalidSettings)
    }

    #[cfg(feature = "ingame")]
    pub fn set_menu_settings(
        &self,
        name: &str,
        settings: &MenuSettings,
    ) -> Result<(), InstanceError> {
        let file = self.get(name)?.dir.join(DEFAULT_INSTANCE_FILE);
        save_instance_settings(&file, settings).map_err(InstanceError::InvalidSettings)
    }
}
