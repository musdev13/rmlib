use musutils;
use std::fs;
use std::path::Path;

use musutils::http::HttpError;

use crate::core::run::legacy_assets::LegacyAssets;

pub async fn process_assets(
    version_json: &serde_json::Value,
    assets_path: &Path,
    aassets: usize,
    soft: bool,
) -> Result<(), Vec<HttpError>> {
    process_assets_reporting(version_json, assets_path, aassets, soft, &|_, _, _| {}).await
}

pub(crate) async fn process_assets_reporting(
    version_json: &serde_json::Value,
    assets_path: &Path,
    aassets: usize,
    soft: bool,
    on_progress: &(dyn Fn(usize, usize, usize) + Send + Sync),
) -> Result<(), Vec<HttpError>> {
    let asset_index_obj = version_json.get("assetIndex");

    let index_id = asset_index_obj
        .and_then(|i| i.get("id"))
        .and_then(|id| id.as_str())
        .unwrap_or("legacy");

    let indexes_dir = assets_path.join("indexes");
    let objects_dir = assets_path.join("objects");
    let virtual_legacy_dir = assets_path.join("virtual").join("legacy");

    let io = |e| vec![HttpError::Io(e)];
    for dir in [&indexes_dir, &objects_dir] {
        fs::create_dir_all(dir).map_err(io)?
    }
    if !crate::core::safe_name(index_id) {
        return Err(vec![HttpError::Io(std::io::Error::other(
            "invalid asset index id",
        ))]);
    }
    let index_file_path = indexes_dir.join(format!("{}.json", index_id));

    let index_sha1 = asset_index_obj
        .and_then(|i| i.get("sha1"))
        .and_then(|s| s.as_str());
    if !super::cached(&index_file_path, index_sha1).await
        && let Some(index_url) = asset_index_obj
            .and_then(|i| i.get("url"))
            .and_then(|u| u.as_str())
    {
        let mut index_downloader = musutils::http::async_downloader::AsyncDownloader::new(
            1,
            musutils::http::async_downloader::HashAlgo::Sha1,
        );
        index_downloader.push(
            index_url.to_string(),
            index_file_path.clone(),
            index_sha1.map(str::to_string),
            None,
            None,
        );
        index_downloader.join().await?;
    }
    if !super::cached(&index_file_path, index_sha1).await {
        return Err(io(std::io::Error::other(
            "asset index is missing or corrupt and no download URL is available",
        )));
    }
    let data = fs::read(index_file_path).map_err(io)?;
    let index: serde_json::Value =
        serde_json::from_slice(&data).map_err(|e| io(std::io::Error::other(e)))?;
    let objects = index["objects"]
        .as_object()
        .ok_or_else(|| io(std::io::Error::other("missing asset objects")))?;
    let mut assets_downloader = musutils::http::async_downloader::AsyncDownloader::new(
        aassets,
        musutils::http::async_downloader::HashAlgo::Sha1,
    );
    let mut legacy_copies = Vec::new();

    // Assets before 1.6 have the same names and other content
    let is_legacy = LegacyAssets::of(version_json) == Some(LegacyAssets::Virtual);

    let mut seen = std::collections::HashSet::new();

    for (resource_name, desc) in objects {
        let hash = desc["hash"].as_str().unwrap_or_default();
        if hash.len() != 40
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            || !crate::core::safe_relative(resource_name)
        {
            return Err(vec![HttpError::Io(std::io::Error::other(
                "invalid asset metadata",
            ))]);
        }

        let subdir = &hash[0..2];
        let object_file_path = objects_dir.join(subdir).join(hash);
        let final_url = format!(
            "https://resources.download.minecraft.net/{}/{}",
            subdir, hash
        );

        if is_legacy {
            let legacy_target = virtual_legacy_dir.join(resource_name);
            if !super::cached(&legacy_target, Some(hash)).await {
                legacy_copies.push((object_file_path.clone(), legacy_target));
            }
        }

        if !seen.insert(hash) {
            continue;
        }
        if soft && super::cached(&object_file_path, Some(hash)).await {
            continue;
        }

        assets_downloader.push(
            final_url,
            object_file_path,
            Some(hash.to_string()),
            None,
            None,
        );
    }

    let downloaded = assets_downloader.join_with_progress(on_progress).await;
    for (src, dst) in legacy_copies {
        if !src.is_file() {
            continue;
        }
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(io)?;
        }
        fs::copy(src, dst).map_err(io)?;
    }
    downloaded.map(|_| ())
}
