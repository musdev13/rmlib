use super::{
    dto::ShaderInfo,
    error::ShaderError,
    info::info_from_path,
    source::{FallbackPolicy, Priority, Source},
};
use std::path::Path;
pub async fn info_priority(
    path: &Path,
    priority: &Priority,
    fallback: &FallbackPolicy,
) -> Result<Option<ShaderInfo>, ShaderError> {
    let mut found = infos_priority(&[path], priority, fallback).await?;
    Ok(found.pop().flatten())
}
/// [`info_priority`] of many files, in their order: Modrinth is asked about all at once.
pub(super) async fn infos_priority(
    paths: &[&Path],
    priority: &Priority,
    fallback: &FallbackPolicy,
) -> Result<Vec<Option<ShaderInfo>>, ShaderError> {
    let mut found = vec![None; paths.len()];
    for source in priority.sources() {
        let left: Vec<usize> = (0..paths.len()).filter(|&i| found[i].is_none()).collect();
        match source {
            Source::Local => {
                for i in left {
                    found[i] = info_from_path(paths[i]).ok();
                }
            }
            Source::Modrinth => {
                let asked: Vec<&Path> = left.iter().map(|&i| paths[i]).collect();
                let answers = match ask_modrinth(&asked).await {
                    Err(e) if !priority.sources().contains(&Source::Local) => {
                        return Err(ShaderError::Modrinth(e));
                    }
                    answers => answers.unwrap_or_default(),
                };
                for (i, info) in left.into_iter().zip(answers) {
                    found[i] = info;
                }
            }
        }
    }
    if matches!(fallback, FallbackPolicy::Placeholder) {
        for (info, path) in found.iter_mut().zip(paths) {
            if info.is_none() {
                *info = Some(info_from_path(path)?);
            }
        }
    }
    Ok(found)
}
#[cfg(feature = "modrinth")]
async fn ask_modrinth(paths: &[&Path]) -> Result<Vec<Option<ShaderInfo>>, String> {
    // A folder cannot be read as a file, so it stays unknown
    let answers = crate::extra::modrinth::identify(paths).await;
    let answers = answers.map_err(|e| e.to_string())?.into_iter().zip(paths);
    let info = answers.map(|(known, path)| {
        let (_, project) = known?;
        let mut info = info_from_path(path).ok()?;
        info.id = Some(project.slug);
        info.description = Some(project.description);
        Some(info)
    });
    Ok(info.collect())
}
#[cfg(not(feature = "modrinth"))]
async fn ask_modrinth(_paths: &[&Path]) -> Result<Vec<Option<ShaderInfo>>, String> {
    Ok(Vec::new())
}
