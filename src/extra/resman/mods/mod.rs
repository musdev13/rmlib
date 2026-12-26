#[cfg(all(feature = "instances", feature = "modrinth"))]
pub(crate) mod compat;
pub mod dto;
pub mod error;
pub mod fields;
pub mod format;
pub mod icon;
pub mod info;
pub mod info_priority;
pub mod lock;
pub mod parse;
pub mod scan;
pub mod scan_priority;
pub mod source;
pub mod toggle;

pub use dto::{ModDependency, ModInfo, ModLoader};
pub use error::ModError;
pub use fields::{info_file_fields, scan_fields, select_fields};
pub use format::{
    Format, info_fields_formatted, info_file_as, render_value, scan_as, scan_fields_formatted,
};
pub use icon::{icons_dir, save_icon};
pub use info::{info_by_id, info_from_file};
pub use info_priority::info_priority;
pub use lock::{
    ModLock, ModLockEntry, ModLockReport, create_lock, load_lock, save_lock, verify_lock,
};
pub use scan::{add, mods_dir, scan, scan_dir};
pub use scan_priority::{scan_priority, scan_priority_dir};
pub use source::{FallbackPolicy, Field, Priority, Source, parse_fields};
pub use toggle::{disable, enable, is_enabled, toggle};
