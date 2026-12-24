use serde_json::Value;

use musutils::http::HttpError;
use std::path::PathBuf;

use crate::core::version::install::InstallOptions;
use crate::core::version::{ErrorType, with_path};

pub async fn install(
    version_id: String,
    fabric_version: String,
    versions_path_option: Option<PathBuf>,
    libs_path_option: Option<PathBuf>,
    assets_path_option: Option<PathBuf>,
) -> Result<(), ErrorType> {
    if !crate::core::safe_name(&version_id) || !crate::core::safe_name(&fabric_version) {
        return Err(ErrorType::InvalidData("invalid version identifier".into()));
    }
    let soft = true;
    let iclient = true;
    let ilibs = true;
    let iassets = true;
    let alibs = 150;
    let aassets = 350;
    let json_path = None;

    let base = crate::core::version::install::install(&InstallOptions {
        version_id: Some(version_id.clone()),
        json_path,
        versions_path: versions_path_option.clone(),
        libs_path: libs_path_option.clone(),
        assets_path: assets_path_option.clone(),
        soft,
        iclient,
        ilibs,
        iassets,
        alibs,
        aassets,
        ..InstallOptions::default()
    })
    .await;

    // Failed downloads and Java of the base version are returned at the end, the install goes on
    let mut java_error = None;
    let (mut failed_libraries, failed_assets) = match base {
        Ok(()) => (0, 0),
        Err(ErrorType::Incomplete { libraries, assets }) => (libraries, assets),
        Err(e @ ErrorType::Java(_)) => {
            java_error = Some(e);
            (0, 0)
        }
        Err(e) => return Err(e),
    };

    let (_, _, _, versions_path, libs_path, _) =
        crate::core::version::install::resolve_installation_paths(
            versions_path_option,
            libs_path_option,
            assets_path_option,
        )?;

    match install_loader(&versions_path, &libs_path, &version_id, &fabric_version).await {
        Ok(()) => {}
        Err(ErrorType::Incomplete { libraries, .. }) => failed_libraries += libraries,
        Err(e) => return Err(e),
    }

    if failed_libraries > 0 || failed_assets > 0 {
        return Err(ErrorType::Incomplete {
            libraries: failed_libraries,
            assets: failed_assets,
        });
    }
    match java_error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// The loader part of [`install`]: the profile JSON and its libraries. Prints nothing.
pub(crate) async fn install_loader(
    versions_path: &std::path::Path,
    libs_path: &std::path::Path,
    version_id: &str,
    fabric_version: &str,
) -> Result<(), ErrorType> {
    let _lock = crate::core::dir_lock::shared(&[versions_path, libs_path]).await;
    let fabric_dir = versions_path
        .join("modloaders")
        .join("fabric")
        .join(version_id);

    musutils::fs::create_dir_all(&fabric_dir).map_err(with_path(&fabric_dir))?;

    let fabric_libs_dir = libs_path.join("modloaders").join("fabric");

    musutils::fs::create_dir_all(&fabric_libs_dir).map_err(with_path(&fabric_libs_dir))?;

    let url = format!(
        "https://meta.fabricmc.net/v2/versions/loader/{}/{}/profile/json",
        version_id, fabric_version
    );

    let json_str = musutils::http::get_json_str(url).await?;

    let json_file_path = fabric_dir.join(format!("{}.json", fabric_version));

    musutils::fs::write(&json_file_path, &json_str).map_err(with_path(&json_file_path))?;

    let parsed_json: Value = serde_json::from_str(&json_str)?;

    download_fabric_libraries(&parsed_json, &fabric_libs_dir, "", 150, true)
        .await
        .map_err(|errors| ErrorType::Incomplete {
            libraries: errors.len(),
            assets: 0,
        })
}

pub async fn download_fabric_libraries(
    version_json: &serde_json::Value,
    fabric_libs_path: &std::path::Path,
    line: &str,
    alibs: usize,
    soft: bool,
) -> Result<(), Vec<HttpError>> {
    crate::core::version::install::download_libraries(
        version_json,
        fabric_libs_path,
        line,
        alibs,
        soft,
    )
    .await
}
