//! Modpacks of CurseForge: `.zip` files with a `manifest.json`, which names files by their
//! numbers. Everything else about them has to be asked for.

mod import;
mod manifest;
mod online;
mod resolve;

pub use import::CurseForgeImport;
pub use manifest::is_curseforge_pack;
pub(super) use manifest::open;
pub use online::{CurseForgePackUpdates, download_curseforge_pack, find_curseforge_pack};
pub(super) use resolve::{Resolved, resolve};

use crate::extra::curseforge::CurseForgeError;
use crate::extra::modrinth::ModrinthError;

/// The downloader is that of Modrinth, which has no key to refuse.
pub(super) fn download_error<E: From<ModrinthError> + From<CurseForgeError>>(
    error: ModrinthError,
) -> E {
    match error {
        ModrinthError::Status { code: 401, .. } => CurseForgeError::Refused.into(),
        error => error.into(),
    }
}
