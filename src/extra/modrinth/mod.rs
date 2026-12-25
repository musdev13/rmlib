pub mod client;
mod download;
pub mod dto;
pub mod error;
pub mod facets;
pub mod hash;
pub mod install;
pub mod project;
pub mod search;
pub mod tag;
mod update;
pub mod user;
pub mod version;

pub(crate) mod loaders;

pub use download::download_to_sha512;
pub use dto::*;
pub use error::ModrinthError;
pub use facets::{
    FacetBuilder, build_query, normalize_limit, page_to_offset, search_index_from_str,
};
#[cfg(feature = "server")]
pub(crate) use install::install_side;
#[cfg(feature = "instances")]
pub(crate) use install::server_only_files;
pub use install::{
    MrpackFile, MrpackInfo, install_mrpack, install_mrpack_with, install_mrpack_without,
    read_mrpack_files, read_mrpack_info,
};
#[cfg(feature = "instances")]
pub(crate) use install::{Pack, PackJob, PackSide, download_pack, skip_files, with_slashes};
pub use loaders::{compatible_loaders, fallback_loaders, prefer_loader, replaces};
pub use search::{SearchOptions, search};
pub use update::latest_versions_from_hashes;
