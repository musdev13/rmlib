use crate::core::download::{Job, batch};
use crate::core::run::{dto::LaunchContext, resolve_environment, verify_libraries::artifacts};
#[cfg(any(
    feature = "fabric",
    feature = "quilt",
    feature = "forge",
    feature = "server"
))]
use crate::core::{download::count_failures, version::ErrorType};
use musutils::http::HttpError;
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

#[cfg(any(
    feature = "fabric",
    feature = "quilt",
    feature = "forge",
    feature = "server"
))]
pub(crate) async fn download_loader_libraries(
    json: &serde_json::Value,
    libs: &Path,
) -> Result<(), ErrorType> {
    match download_libraries(json, libs, "", 150, true).await {
        Ok(()) => Ok(()),
        Err(errors) => Err(ErrorType::Incomplete {
            libraries: count_failures(errors)?,
            assets: 0,
        }),
    }
}

pub(crate) async fn download_libraries_reporting(
    json: &serde_json::Value,
    libs: &Path,
    _line: &str,
    alibs: usize,
    soft: bool,
    on_progress: &(dyn Fn(usize, usize, usize) + Send + Sync),
) -> Result<(), Vec<HttpError>> {
    let mut jobs = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for a in artifacts(json, &context()).map_err(|e| vec![HttpError::Io(e)])? {
        let path = libs.join(a.path);
        if !seen.insert(path.clone()) {
            continue;
        }
        if soft && path.is_file() && super::cached(&path, a.sha1.as_deref()).await {
            continue;
        }
        jobs.push(Job {
            url: a.url,
            path,
            sha1: a.sha1,
            size: a.size,
        });
    }
    batch(jobs, alibs, on_progress).await
}
