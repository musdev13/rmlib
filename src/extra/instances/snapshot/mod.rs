//! Snapshots of an instance: mods, settings and packs, never worlds or tokens.
//!
//! Everything is kept in `<instance>/.rml/snapshots`; files are stored once by
//! their SHA-256. A change that can fail half way (a rollback, an upgrade)
//! first takes an automatic snapshot and writes a journal naming it, so the
//! previous state can be restored even after a crash.

mod apply;
mod dto;
mod error;
mod objects;
mod scan;
mod store;

pub use dto::{Change, RollbackPlan, RollbackReport, SnapshotEvent, SnapshotInfo, SnapshotKind};
pub use error::SnapshotError;
pub(super) use store::pending;
pub use store::{KEEP_AUTOMATIC, Snapshots};
#[cfg(feature = "modrinth")]
pub(crate) use store::{Locked, STAGING_PREFIX, TransactionError, remove_leftovers};
#[cfg(feature = "modrinth")]
pub(crate) use {
    apply::locate,
    scan::{PACK_FILE, ignores_case, is_pack_path},
};
