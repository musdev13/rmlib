//! CurseForge: search, metadata, downloads and installation. Every request needs an API
//! key, which the launcher passes. Nothing that the API answers is stored on the disk.

mod blocked;
mod categories;
mod client;
mod downloads;
pub mod dto;
mod error;
mod files;
mod fingerprint;
mod install;
mod newest;
mod projects;
mod search;

pub use blocked::BlockedFile;
#[cfg(all(feature = "modrinth", feature = "instances"))]
pub(crate) use blocked::checked_sha1;
pub use client::{API_BASE, CurseForge, KEY_VARIABLE};
pub use downloads::{downloads_dir, find_downloaded};
pub use dto::*;
pub use error::CurseForgeError;
pub use files::FileFilters;
#[cfg(all(feature = "modrinth", feature = "instances"))]
pub(crate) use fingerprint::Print;
pub use fingerprint::{fingerprint, fingerprint_file};
#[cfg(all(feature = "modrinth", feature = "instances"))]
pub(crate) use install::copy_checked;
pub use search::{MAX_PAGE_SIZE, MAX_RESULTS, SearchOptions};
