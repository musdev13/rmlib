//! The plugins of a server made from Bukkit, in `plugins`.

mod dto;
mod parse;
mod scan;
mod toggle;

pub use dto::PluginInfo;
pub use scan::{add, info_from_file, plugins_dir, scan_dir};
pub use toggle::{disable, enable, is_enabled, toggle};
