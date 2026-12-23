//! Worlds of an instance: listing, zip backups and restoring them.
//!
//! Backups are `<instance>/rml-backups/worlds/<world>/<id>.zip`. They are outside
//! `saves`, so the game never sees them, and travel with the instance.

mod archive;
mod backup;
mod error;
mod in_use;
mod launch;
mod recover;
mod restore;

pub use backup::{BackupInfo, BackupOptions, BackupReason, WorldInfo, Worlds};
pub use error::WorldError;
pub(super) use launch::before_launch;
pub use recover::Recovery;
pub use restore::{RestoreOptions, Restored};
