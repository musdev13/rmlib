use musutils;
use std::path::{Path, PathBuf};

use crate::core::version::{ErrorType, with_path};

pub fn prepare_version_files(
    versions_path: &Path,
    libs_path: &Path,
    assets_path: &Path,
    version_id: &str,
    version_json_str: &str,
    line: &str,
) -> Result<PathBuf, ErrorType> {
    print!(
        "{}: creating directories... ",
        musutils::types::Status::Task.as_colored_str()
    );

    let version_path = versions_path.join(version_id);
    for dir in [versions_path, libs_path, assets_path, &version_path] {
        musutils::fs::create_dir_all(dir).map_err(with_path(dir))?;
    }
    println!("{}", musutils::types::Status::Ok.as_colored_str());

    println!("{}", line);

    print!(
        "{}: writing `{}.json`... ",
        musutils::types::Status::Task.as_colored_str(),
        version_id
    );

    let json_file_path = version_path.join(format!("{}.json", version_id));
    musutils::fs::write(&json_file_path, version_json_str).map_err(with_path(&json_file_path))?;

    println!("{}", musutils::types::Status::Ok.as_colored_str());

    Ok(version_path)
}
