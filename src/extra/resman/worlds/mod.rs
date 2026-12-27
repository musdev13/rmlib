//! Worlds of a game directory: listing, zip backups and restoring them.
//!
//! Backups are `<game dir>/rml-backups/worlds/<world>/<id>.zip`. They are outside
//! `saves`, so the game never sees them, and travel with the game directory.

mod archive;
mod backup;
mod error;
mod import;
mod in_use;
mod progress;
mod recover;
mod restore;

pub use backup::{BackupInfo, BackupOptions, BackupReason, WorldInfo, Worlds};
pub use error::WorldError;
pub use import::ImportedWorld;
#[cfg(feature = "server")]
pub(crate) use in_use::in_use;
pub use progress::WorldProgress;
pub use recover::Recovery;
pub use restore::{RestoreOptions, Restored};
