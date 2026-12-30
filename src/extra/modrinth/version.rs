use super::client::get_json;
use super::dto::{Version, VersionFilters, VersionType};
use super::error::ModrinthError;
use super::project::IDS_BATCH;

pub async fn get_version(version_id: &str) -> Result<Version, ModrinthError> {
    if version_id.is_empty() {
        return Err(ModrinthError::InvalidArgument(
            "version id is empty".to_string(),
        ));
    }
    get_json(&format!("/version/{version_id}"), &[]).await
}

/// Many versions at once. Those that Modrinth does not know are absent.
pub async fn get_versions(ids: &[String]) -> Result<Vec<Version>, ModrinthError> {
    let mut found = Vec::new();
    for batch in ids.chunks(IDS_BATCH) {
        let ids = serde_json::to_string(batch)?;
        let versions: Vec<Version> = get_json("/versions", &[("ids", ids)]).await?;
        found.extend(versions);
    }
    Ok(found)
}

pub async fn get_version_by_hash(hash: &str) -> Result<Version, ModrinthError> {
    if hash.is_empty() {
        return Err(ModrinthError::InvalidArgument("hash is empty".to_string()));
    }
    get_json(&format!("/version_file/{hash}"), &[]).await
}

pub async fn versions_from_hashes(
    hashes: &[&str],
) -> Result<std::collections::HashMap<String, Version>, ModrinthError> {
    use super::client::{api_base, client, parse_response};
    if hashes
        .iter()
        .any(|h| h.len() != 40 || !h.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(ModrinthError::InvalidArgument("invalid SHA-1".into()));
    }
    let response = client()
        .post(format!("{}/version_files", api_base()))
        .json(&serde_json::json!({"hashes":hashes,"algorithm":"sha1"}))
        .send()
        .await?;
    parse_response(response).await
}
pub async fn get_version_from_hash(hash: &str) -> Result<Version, ModrinthError> {
    let hash = hash.to_ascii_lowercase();
    versions_from_hashes(&[&hash])
        .await?
        .remove(&hash)
        .ok_or_else(|| ModrinthError::NotFound(hash))
}

pub async fn get_project_versions(
    project_id: &str,
    filters: &VersionFilters,
) -> Result<Vec<Version>, ModrinthError> {
    if project_id.is_empty() {
        return Err(ModrinthError::InvalidArgument(
            "project id is empty".to_string(),
        ));
    }
    let mut q: Vec<(&str, String)> = Vec::new();
    if let Some(gv) = &filters.game_versions {
        let s = serde_json::to_string(gv)?;
        q.push(("game_versions", s));
    }
    if let Some(loaders) = &filters.loaders {
        let s = serde_json::to_string(loaders)?;
        q.push(("loaders", s));
    }
    get_json(&format!("/project/{project_id}/version"), &q).await
}

pub fn filter_versions(versions: &[Version], filters: &VersionFilters) -> Vec<Version> {
    versions
        .iter()
        .filter(|v| match filters.version_type {
            Some(VersionType::Release) => v.is_release(),
            Some(VersionType::Beta) => v.is_beta(),
            Some(VersionType::Alpha) => v.is_alpha(),
            None => true,
        })
        .filter(|v| match &filters.game_versions {
            Some(gvs) => gvs.iter().any(|g| v.supports_game_version(g)),
            None => true,
        })
        .filter(|v| match &filters.loaders {
            Some(ls) => ls.iter().any(|l| v.supports_loader(l)),
            None => true,
        })
        .cloned()
        .collect()
}

pub fn select_compatible_version<'a>(
    versions: &'a [Version],
    game_version: Option<&str>,
    loader: Option<&str>,
    version_type: Option<VersionType>,
) -> Option<&'a Version> {
    versions.iter().find(|v| {
        game_version
            .map(|g| v.supports_game_version(g))
            .unwrap_or(true)
            && loader.map(|l| v.supports_loader(l)).unwrap_or(true)
            && match version_type {
                Some(VersionType::Release) => v.is_release(),
                Some(VersionType::Beta) => v.is_beta(),
                Some(VersionType::Alpha) => v.is_alpha(),
                None => true,
            }
    })
}
