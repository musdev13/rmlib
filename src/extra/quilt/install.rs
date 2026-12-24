use std::path::PathBuf;

use super::META;
use crate::core::version::ErrorType;

pub async fn install(
    version_id: String,
    quilt_version: String,
    versions_path_option: Option<PathBuf>,
    libs_path_option: Option<PathBuf>,
    assets_path_option: Option<PathBuf>,
) -> Result<(), ErrorType> {
    crate::extra::fabric_meta::install(
        &META,
        version_id,
        quilt_version,
        versions_path_option,
        libs_path_option,
        assets_path_option,
    )
    .await
}
