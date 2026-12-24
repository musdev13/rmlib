use std::collections::HashMap;

use super::client::{api_base, client, parse_response};
use super::dto::{Version, VersionType};
use super::error::ModrinthError;

/// For each known SHA-1, the newest version of its project that fits the loaders,
/// game versions and release channels. Unknown and unfitting files are absent.
pub async fn latest_versions_from_hashes(
    hashes: &[&str],
    loaders: &[&str],
    game_versions: &[&str],
    version_types: &[VersionType],
) -> Result<HashMap<String, Version>, ModrinthError> {
    if hashes
        .iter()
        .any(|h| h.len() != 40 || !h.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(ModrinthError::InvalidArgument("invalid SHA-1".into()));
    }
    let response = client()
        .post(format!("{}/version_files/update", api_base()))
        .json(&serde_json::json!({
            "hashes": hashes,
            "algorithm": "sha1",
            "loaders": loaders,
            "game_versions": game_versions,
            "version_types": version_types,
        }))
        .send()
        .await?;
    parse_response(response).await
}
