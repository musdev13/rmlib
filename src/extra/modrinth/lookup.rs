use std::path::Path;

use super::dto::{Project, Version};
use super::error::ModrinthError;
use super::hash::sha1_file;
use super::project::projects_by_id;
use super::version::versions_from_hashes;

const HASHES_BATCH: usize = 500;

/// What each of the files is, in their order; `None` for one that Modrinth does not
/// know or that cannot be read.
pub(crate) async fn identify(
    files: &[&Path],
) -> Result<Vec<Option<(Version, Project)>>, ModrinthError> {
    let hashes: Vec<Option<String>> = files.iter().map(|file| sha1_file(file).ok()).collect();
    let known: Vec<&str> = hashes.iter().flatten().map(String::as_str).collect();
    let mut versions = std::collections::HashMap::new();
    for batch in known.chunks(HASHES_BATCH) {
        versions.extend(versions_from_hashes(batch).await?);
    }
    let projects = projects_by_id(versions.values().map(|v| v.project_id.clone())).await?;
    let of_file = |hash: &Option<String>| {
        let version = versions.get(hash.as_ref()?)?;
        let project = projects.get(&version.project_id)?;
        Some((version.clone(), project.clone()))
    };
    Ok(hashes.iter().map(of_file).collect())
}
