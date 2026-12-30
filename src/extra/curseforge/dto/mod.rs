mod file;
mod install;
mod kind;
mod project;

use serde::{Deserialize, Deserializer};

pub use file::{Dependency, FileHash, FileIndex, ProjectFile};
pub use install::{InstallParams, InstallResult, InstalledFile, SkipReason, SkippedDependency};
pub(super) use kind::{FORGE, loader_number};
pub use kind::{LOADERS, ProjectClass, ReleaseType, SearchSort};
pub use project::{Asset, Author, Category, FingerprintMatch, Links, Project, SearchResponse};

/// The API gives `null` for what is not there.
fn or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(
    from: D,
) -> Result<T, D::Error> {
    Ok(Option::deserialize(from)?.unwrap_or_default())
}

#[derive(Debug, Deserialize)]
pub(super) struct Data<T> {
    pub data: T,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Pagination {
    pub index: u32,
    pub page_size: u32,
    pub total_count: u64,
}

#[derive(Debug, Deserialize)]
pub(super) struct Paged<T> {
    pub data: Vec<T>,
    #[serde(default)]
    pub pagination: Pagination,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Matches {
    #[serde(deserialize_with = "or_default")]
    pub exact_matches: Vec<FingerprintMatch>,
}
