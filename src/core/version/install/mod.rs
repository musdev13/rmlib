mod download_client_jar;
mod download_libraries;
mod extract_native_libraries;
#[allow(clippy::module_inception)]
pub mod install;
mod prepare_version_files;
mod process_assets;
mod resolve_installation_paths;
mod resolve_version_data;

pub use download_client_jar::download_client_jar;
pub use download_libraries::download_libraries;
pub use extract_native_libraries::{extract_native_libraries, extract_version_natives};
pub use install::{InstallOptions, install};
pub use prepare_version_files::prepare_version_files;
pub use process_assets::process_assets;
pub use resolve_installation_paths::resolve_installation_paths;
pub use resolve_version_data::resolve_version_data;

async fn cached(path: &std::path::Path, expected: Option<&str>) -> bool {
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
    let actual = digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    actual.eq_ignore_ascii_case(hash)
}
