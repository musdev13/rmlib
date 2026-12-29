use std::path::{Path, PathBuf};

use musutils::types::Status;
use serde_json::{Map, Value, json};

use crate::core::config::APP_NAME;

const FILE: &str = "menu.json";
/// The key of `rml.json`.
const INSTANCE_KEY: &str = "menu";

pub const DEFAULT_HOTKEY: &str = "rshift";

/// The keys a tap of which can open the menu.
pub const HOTKEYS: [&str; 13] = [
    "rshift", "rctrl", "ralt", "insert", "home", "end", "pageup", "pagedown", "f6", "f7", "f8",
    "f9", "f10",
];

/// The name in [`HOTKEYS`], whatever the case of `name`.
pub fn parse_hotkey(name: &str) -> Option<&'static str> {
    HOTKEYS
        .into_iter()
        .find(|key| key.eq_ignore_ascii_case(name.trim()))
}

/// What is said about the menu in one place; `None` leaves it to the next one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct MenuSettings {
    /// Off if nothing says otherwise.
    pub enabled: Option<bool>,
    /// One of [`HOTKEYS`]; [`DEFAULT_HOTKEY`] if nothing says otherwise.
    pub hotkey: Option<String>,
    /// Sets `preferredGraphicsBackend:"opengl"` in `options.txt` of the game, for
    /// versions that have this option: the menu cannot be drawn with Vulkan. This
    /// changes the game's own setting. Off if nothing says otherwise.
    pub opengl: Option<bool>,
}

impl MenuSettings {
    /// These settings, completed with those of `base`.
    pub fn or(&self, base: &MenuSettings) -> MenuSettings {
        MenuSettings {
            enabled: self.enabled.or(base.enabled),
            hotkey: self.hotkey.clone().or_else(|| base.hotkey.clone()),
            opengl: self.opengl.or(base.opengl),
        }
    }

    fn from_value(value: &Value) -> Result<Self, String> {
        let object = value.as_object().ok_or("expected an object")?;
        let flag = |key: &str| match object.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bool(on)) => Ok(Some(*on)),
            Some(_) => Err(format!("{key} must be true or false")),
        };
        let hotkey = match object.get("hotkey") {
            None | Some(Value::Null) => None,
            Some(Value::String(name)) => Some(name.clone()),
            Some(_) => return Err("hotkey must be a string".into()),
        };
        Ok(Self {
            enabled: flag("enabled")?,
            hotkey,
            opengl: flag("opengl")?,
        })
    }

    /// Writes these settings into `object`, keeping the keys this does not know.
    fn store(&self, object: &mut Map<String, Value>) {
        for (key, value) in [
            ("enabled", self.enabled.map(|on| json!(on))),
            ("hotkey", self.hotkey.as_ref().map(|name| json!(name))),
            ("opengl", self.opengl.map(|on| json!(on))),
        ] {
            match value {
                Some(value) => object.insert(key.into(), value),
                None => object.remove(key),
            };
        }
    }
}

/// The file with the settings for all games.
pub fn global_settings_path() -> PathBuf {
    musutils::fs::config::config_path(APP_NAME, FILE)
}

/// The object in `path`, empty if there is no file.
fn read(path: &Path) -> Result<Map<String, Value>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: &Path, object: &Map<String, Value>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(object).map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    musutils::fs::write_atomic(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The settings for all games, stored at [`global_settings_path`].
pub fn load_global_settings() -> Result<MenuSettings, String> {
    load_settings_file(&global_settings_path())
}

pub fn save_global_settings(settings: &MenuSettings) -> Result<(), String> {
    save_settings_file(&global_settings_path(), settings)
}

/// The settings for all games, in the file at `path`.
pub fn load_settings_file(path: &Path) -> Result<MenuSettings, String> {
    MenuSettings::from_value(&Value::Object(read(path)?))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Stores them in the file at `path`, keeping its other keys.
pub fn save_settings_file(path: &Path, settings: &MenuSettings) -> Result<(), String> {
    let mut object = read(path)?;
    settings.store(&mut object);
    write(path, &object)
}

/// The settings stored in the `rml.json` file at `path`.
pub fn load_instance_settings(path: &Path) -> Result<MenuSettings, String> {
    match read(path)?.get(INSTANCE_KEY) {
        None | Some(Value::Null) => Ok(MenuSettings::default()),
        Some(value) => MenuSettings::from_value(value)
            .map_err(|e| format!("{}: invalid menu: {e}", path.display())),
    }
}

/// Stores the settings in the `rml.json` file at `path`, keeping its other keys.
pub fn save_instance_settings(path: &Path, settings: &MenuSettings) -> Result<(), String> {
    let mut object = read(path)?;
    let mut menu = match object.remove(INSTANCE_KEY) {
        Some(Value::Object(menu)) => menu,
        _ => Map::new(),
    };
    settings.store(&mut menu);
    if !menu.is_empty() {
        object.insert(INSTANCE_KEY.into(), Value::Object(menu));
    }
    write(path, &object)
}

/// `said` for one launch, completed with the settings in `instance_file` and then
/// with those for all games. A file that cannot be read is reported and skipped.
pub fn complete(said: &MenuSettings, instance_file: Option<&Path>) -> MenuSettings {
    let stored = |result: Result<MenuSettings, String>| {
        result.unwrap_or_else(|e| {
            eprintln!(
                "{}: in-game menu settings ignored: {e}",
                Status::Warn.as_colored_str()
            );
            MenuSettings::default()
        })
    };
    let mut settings = said.clone();
    if let Some(path) = instance_file {
        settings = settings.or(&stored(load_instance_settings(path)));
    }
    settings.or(&stored(load_global_settings()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(enabled: Option<bool>, hotkey: Option<&str>) -> MenuSettings {
        MenuSettings {
            enabled,
            hotkey: hotkey.map(str::to_string),
            opengl: None,
        }
    }

    #[test]
    fn the_nearer_setting_wins() {
        let near = settings(Some(false), None);
        let far = settings(Some(true), Some("f8"));
        assert_eq!(near.or(&far), settings(Some(false), Some("f8")));
    }

    #[test]
    fn hotkeys_are_names_of_the_list() {
        assert_eq!(parse_hotkey(" RShift"), Some(DEFAULT_HOTKEY));
        assert_eq!(parse_hotkey("escape"), None);
    }

    #[test]
    fn an_instance_keeps_its_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rml.json");
        std::fs::write(&path, r#"{"version_id":"1.21","menu":{"other":1}}"#).unwrap();
        let on = settings(Some(true), Some("insert"));
        save_instance_settings(&path, &on).unwrap();
        assert_eq!(load_instance_settings(&path).unwrap(), on);
        let value: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(value["version_id"], "1.21");
        assert_eq!(value["menu"]["other"], 1);
        save_instance_settings(&path, &MenuSettings::default()).unwrap();
        assert_eq!(
            load_instance_settings(&path).unwrap(),
            MenuSettings::default()
        );
    }

    #[test]
    fn a_wrong_value_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rml.json");
        std::fs::write(&path, r#"{"menu":{"enabled":"yes"}}"#).unwrap();
        assert!(load_instance_settings(&path).is_err());
    }
}
