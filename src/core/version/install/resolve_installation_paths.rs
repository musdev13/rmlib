use std::path::PathBuf;

use crate::core::config::Paths;
use crate::core::version::ErrorType;
use musutils;

pub fn resolve_installation_paths(
    versions_path_option: Option<PathBuf>,
    libs_path_option: Option<PathBuf>,
    assets_path_option: Option<PathBuf>,
) -> Result<(bool, bool, bool, PathBuf, PathBuf, PathBuf), ErrorType> {
    let is_custom_versions_path = versions_path_option.is_some();
    let is_custom_libs_path = libs_path_option.is_some();
    let is_custom_assets_path = assets_path_option.is_some();

    let (versions_path, libs_path, assets_path) =
        match (versions_path_option, libs_path_option, assets_path_option) {
            // The config is not needed, so a broken one must not fail the install
            (Some(versions), Some(libs), Some(assets)) => (versions, libs, assets),
            (versions, libs, assets) => {
                let paths = Paths::load()?;
                (
                    versions.unwrap_or_else(|| PathBuf::from(paths.versions)),
                    libs.unwrap_or_else(|| PathBuf::from(paths.libs)),
                    assets.unwrap_or_else(|| PathBuf::from(paths.assets)),
                )
            }
        };
    let versions_path = musutils::fs::expand(versions_path);
    let libs_path = musutils::fs::expand(libs_path);
    let assets_path = musutils::fs::expand(assets_path);

    Ok((
        is_custom_versions_path,
        is_custom_libs_path,
        is_custom_assets_path,
        versions_path,
        libs_path,
        assets_path,
    ))
}
