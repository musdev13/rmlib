mod download_client_jar;
mod download_libraries;
mod extract_native_libraries;
#[allow(clippy::module_inception)]
pub mod install;
mod install_event;
mod install_options;
mod prepare_version_files;
mod process_assets;
mod resolve_installation_paths;
mod resolve_version_data;
mod verify;
pub use crate::core::download::DownloadBytes;
pub use download_client_jar::download_client_jar;
pub use download_libraries::download_libraries;
pub(crate) use download_libraries::download_libraries_reporting;
#[cfg(any(
    feature = "fabric",
    feature = "quilt",
    feature = "forge",
    feature = "server"
))]
pub(crate) use download_libraries::download_loader_libraries;
pub use extract_native_libraries::{extract_native_libraries, extract_version_natives};
pub use install::{install, install_with, install_with_cancel};
pub use install_event::{InstallEvent, InstallStage};
pub use install_options::InstallOptions;
pub use prepare_version_files::prepare_version_files;
pub use process_assets::process_assets;
pub(crate) use process_assets::process_assets_reporting;
pub use resolve_installation_paths::resolve_installation_paths;
pub use resolve_version_data::resolve_version_data;
pub(crate) use verify::sha1_file;
pub use verify::{InstallVerification, verify_installation, verify_installation_with};

pub(crate) async fn cached(path: &std::path::Path, expected: Option<&str>) -> bool {
    use sha1::{Digest, Sha1};
    use tokio::io::AsyncReadExt;
    let Some(hash) = expected else {
        return path.is_file();
    };
    let Ok(mut file) = tokio::fs::File::open(path).await else {
        return false;
    };
    let mut buf = vec![0; 65536];
    let mut digest = Sha1::new();
    loop {
        match file.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => digest.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
        .eq_ignore_ascii_case(hash)
}
