use std::path::PathBuf;

use crate::core::version;
use crate::core::version::ErrorType;

#[allow(clippy::too_many_arguments)]
pub async fn install(
    version_id: Option<String>,
    json_path: Option<PathBuf>,
    versions_path_option: Option<PathBuf>,
    libs_path_option: Option<PathBuf>,
    assets_path_option: Option<PathBuf>,
    soft: bool,
    iclient: bool,
    ilibs: bool,
    iassets: bool,
    alibs: usize,
    aassets: usize,
) -> Result<(), ErrorType> {
    let line = "";

    let (version_id, version_json_str) =
        version::install::resolve_version_data(version_id, json_path).await?;

    let (
        _is_custom_versions_path,
        _is_custom_libs_path,
        _is_custom_assets_path,
        versions_path,
        libs_path,
        assets_path,
    ) = version::install::resolve_installation_paths(
        versions_path_option,
        libs_path_option,
        assets_path_option,
    )?;

    let version_path = version::install::prepare_version_files(
        &versions_path,
        &libs_path,
        &assets_path,
        &version_id,
        &version_json_str,
        line,
    )?;

    let version_json: serde_json::Value = serde_json::from_str(&version_json_str)?;

    let mut failed_libraries = 0;
    let mut failed_assets = 0;

    if iclient {
        version::install::download_client_jar(&version_json, &version_path, &version_id, soft)
            .await?;
    }
    if ilibs {
        if let Err(errors) =
            version::install::download_libraries(&version_json, &libs_path, line, alibs, soft).await
        {
            failed_libraries = errors.len();
        }
        if failed_libraries == 0 {
            super::extract_version_natives(&version_json, &libs_path, &version_id)?;
        }
    }
    if iassets
        && let Err(errors) =
            version::install::process_assets(&version_json, &assets_path, aassets, soft).await
    {
        failed_assets = errors.len().max(1);
    }

    if failed_libraries > 0 || failed_assets > 0 {
        return Err(ErrorType::Incomplete {
            libraries: failed_libraries,
            assets: failed_assets,
        });
    }
    Ok(())
}

/// Named settings for installing a version or a local manifest.
#[derive(Clone, Debug)]
pub struct InstallOptions {
    pub version_id: Option<String>,
    pub json_path: Option<PathBuf>,
    pub versions: Option<PathBuf>,
    pub libraries: Option<PathBuf>,
    pub assets: Option<PathBuf>,
    pub soft: bool,
    pub download_client: bool,
    pub download_libraries: bool,
    pub download_assets: bool,
    pub library_concurrency: usize,
    pub asset_concurrency: usize,
}
impl Default for InstallOptions {
    fn default() -> Self {
        Self {
            version_id: None,
            json_path: None,
            versions: None,
            libraries: None,
            assets: None,
            soft: true,
            download_client: true,
            download_libraries: true,
            download_assets: true,
            library_concurrency: 16,
            asset_concurrency: 32,
        }
    }
}
impl InstallOptions {
    pub async fn install(self) -> Result<(), ErrorType> {
        if self.version_id.is_some() && self.json_path.is_some() {
            return Err(ErrorType::InvalidData(
                "choose either version_id or json_path".into(),
            ));
        }
        install(
            self.version_id,
            self.json_path,
            self.versions,
            self.libraries,
            self.assets,
            self.soft,
            self.download_client,
            self.download_libraries,
            self.download_assets,
            self.library_concurrency,
            self.asset_concurrency,
        )
        .await
    }
}
