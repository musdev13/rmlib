use crate::core::run::{dto::LaunchContext, resolve_environment, verify_libraries::artifacts};
use musutils::http::{
    HttpError,
    async_downloader::{AsyncDownloader, HashAlgo},
};
use std::path::Path;
pub(super) fn context() -> LaunchContext {
    let env = resolve_environment();
    LaunchContext {
        my_os: env.my_os,
        my_arch: env.my_arch,
        placeholders: Default::default(),
    }
}
pub async fn download_libraries(
    json: &serde_json::Value,
    libs: &Path,
    _line: &str,
    alibs: usize,
    soft: bool,
) -> Result<(), Vec<HttpError>> {
    download_libraries_reporting(json, libs, _line, alibs, soft, &|_, _, _| {}).await
}

pub(crate) async fn download_libraries_reporting(
    json: &serde_json::Value,
    libs: &Path,
    _line: &str,
    alibs: usize,
    soft: bool,
    on_progress: &(dyn Fn(usize, usize, usize) + Send + Sync),
) -> Result<(), Vec<HttpError>> {
    let mut downloader = AsyncDownloader::new(alibs, HashAlgo::Sha1);
    let mut seen = std::collections::HashSet::new();
    for a in artifacts(json, &context()).map_err(|e| vec![HttpError::Io(e)])? {
        let path = libs.join(a.path);
        if !seen.insert(path.clone()) {
            continue;
        }
        if soft && path.is_file() && super::cached(&path, a.sha1.as_deref()).await {
            continue;
        }
        downloader.push(a.url, path, a.sha1, None, None);
    }
    downloader.join_with_progress(on_progress).await
}
