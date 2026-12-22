use musutils;
use std::path::{Path, PathBuf};

use crate::core::version::{ErrorType, with_path};

pub fn prepare_version_files(
    versions_path: &Path,
    libs_path: &Path,
    assets_path: &Path,
    version_id: &str,
    version_json_str: &str,
    _line: &str,
) -> Result<PathBuf, ErrorType> {
    if !crate::core::safe_name(version_id) {
        return Err(ErrorType::InvalidData("invalid version id".into()));
    }
    let version_path = versions_path.join(version_id);
    for dir in [versions_path, libs_path, assets_path, &version_path] {
        musutils::fs::create_dir_all(dir).map_err(with_path(dir))?;
    }

    let json_file_path = version_path.join(format!("{}.json", version_id));
    musutils::fs::write_atomic(&json_file_path, version_json_str)
        .map_err(with_path(&json_file_path))?;

    Ok(version_path)
}
