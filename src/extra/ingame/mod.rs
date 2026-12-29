//! The menu inside the game: a Java agent the launcher carries and adds to the launch.
//!
//! Its settings are kept in `menu.json` of the configuration directory for all games and
//! under the key `menu` of an instance's `rml.json`. A launch takes them from
//! [`LaunchExtras::menu`](crate::core::run::LaunchExtras), which [`complete`] fills.
//! Nothing that goes wrong here stops the game from starting.

mod agent;
mod graphics;
mod settings;

pub(crate) use agent::argument;
pub(crate) use graphics::prefer_opengl;
pub use settings::{
    DEFAULT_HOTKEY, HOTKEYS, MenuSettings, complete, global_settings_path, load_global_settings,
    load_instance_settings, load_settings_file, parse_hotkey, save_global_settings,
    save_instance_settings, save_settings_file,
};
