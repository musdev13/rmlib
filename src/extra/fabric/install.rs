use std::path::PathBuf;

use super::META;
use crate::core::version::ErrorType;

pub async fn install(
    version_id: String,
    fabric_version: String,
    versions_path_option: Option<PathBuf>,
    libs_path_option: Option<PathBuf>,
    assets_path_option: Option<PathBuf>,
) -> Result<(), ErrorType> {
    crate::extra::fabric_meta::install(
        &META,
        version_id,
        fabric_version,
        versions_path_option,
        libs_path_option,
        assets_path_option,
    )
    .await
}
