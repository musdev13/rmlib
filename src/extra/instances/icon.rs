//! The chosen icon of an instance, stored as `icon` in `rml.json`.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::error::InstanceError;
use super::shortcut::{ShortcutError, folders};
use super::store::Instances;
use crate::core::icons;
use crate::extra::profiles::DEFAULT_INSTANCE_FILE;

const KEY: &str = "icon";
/// The picture of a game directory, used if no icon is chosen.
const OWN: &str = "icon.png";

/// What [`Instances::set_icon`] did besides storing the choice.
#[derive(Debug)]
#[non_exhaustive]
pub struct IconChange {
    /// The shortcuts whose icon was changed.
    pub shortcuts: Vec<PathBuf>,
    /// Why a shortcut still has the old icon; the choice is stored nevertheless.
    pub shortcut_error: Option<ShortcutError>,
}

fn read(dir: &Path) -> Result<Map<String, Value>, InstanceError> {
    let path = dir.join(DEFAULT_INSTANCE_FILE);
    let text = std::fs::read_to_string(&path).map_err(InstanceError::io(&path))?;
    serde_json::from_str(&text).map_err(|source| InstanceError::Json { path, source })
}

fn icon_of(object: &Map<String, Value>) -> Result<Option<String>, InstanceError> {
    match object.get(KEY) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_str()
            .filter(|name| icons::is_icon_name(name))
            .map(|name| Some(name.to_string()))
            .ok_or_else(|| {
                InstanceError::InvalidSettings(format!(
                    "{KEY} in rml.json must be the name of an icon"
                ))
            }),
    }
}

impl Instances {
    /// The name of the chosen icon; its file may be gone.
    pub fn icon(&self, name: &str) -> Result<Option<String>, InstanceError> {
        icon_of(&read(&self.get(name)?.dir)?)
    }

    /// The picture of the instance: the chosen icon, else its `icon.png`, else
    /// [`icons::UNKNOWN`]; `None` if there is none of them. An invalid stored
    /// name counts as none.
    pub fn icon_path(&self, name: &str) -> Result<Option<PathBuf>, InstanceError> {
        let dir = self.get(name)?.dir;
        let chosen = icon_of(&read(&dir)?).unwrap_or_default();
        Ok(icons::resolve(chosen.as_deref(), Some(&dir.join(OWN))))
    }

    /// Chooses an icon of [`icons::icons_dir`], or none, and gives it to the
    /// shortcuts that the instance has.
    pub fn set_icon(&self, name: &str, icon: Option<&str>) -> Result<IconChange, InstanceError> {
        if let Some(icon) = icon
            && icons::find(icon).is_none()
        {
            return Err(InstanceError::InvalidSettings(format!(
                "no icon {icon:?} in {}",
                icons::icons_dir().display()
            )));
        }
        let dir = self.get(name)?.dir;
        let path = dir.join(DEFAULT_INSTANCE_FILE);
        let mut object = read(&dir)?;
        match icon {
            Some(icon) => object.insert(KEY.into(), icon.into()),
            None => object.remove(KEY),
        };
        let text = serde_json::to_string_pretty(&object).map_err(|source| InstanceError::Json {
            path: path.clone(),
            source,
        })?;
        musutils::fs::write_atomic(&path, text).map_err(InstanceError::io(&path))?;

        let picture = icons::resolve(icon, Some(&dir.join(OWN)));
        let (shortcuts, shortcut_error) =
            super::shortcut::refresh_icon(&folders(), name, &dir, picture.as_deref());
        Ok(IconChange {
            shortcuts,
            shortcut_error,
        })
    }
}
