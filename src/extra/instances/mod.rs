//! Named instances: each is a game directory under `instances_path` with its own
//! settings in `rml.json`. Versions, assets, libraries and Java stay shared.
//!
//! Nothing here prints: callers follow progress through callbacks. The loader
//! installers and the Java installer of `core` do report to the terminal.

pub mod crash;
mod error;
mod install;
mod launch;
#[cfg(feature = "modrinth")]
mod mrpack;
mod name;
mod store;
pub mod worlds;

pub use error::InstanceError;
pub use launch::{LaunchOutput, PlayEvent, PlayOptions, PreparedLaunch, launch};
#[cfg(feature = "modrinth")]
pub use mrpack::PackImport;
pub use name::{sanitize_name, validate_name};
pub use store::{Instance, Instances, Loader, PackInfo};
