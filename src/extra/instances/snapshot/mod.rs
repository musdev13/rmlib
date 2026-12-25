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
pub use store::{KEEP_AUTOMATIC, Snapshots};
#[cfg(all(
    feature = "modrinth",
    any(
        feature = "resman-mods",
        feature = "resman-resourcepacks",
        feature = "resman-shaders",
        feature = "server"
    )
))]
pub(crate) use store::{Locked, TransactionError};
