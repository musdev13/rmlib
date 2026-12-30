use std::path::Path;

use super::dto::ResourcepackInfo;
use super::error::RpError;
use super::source::{FallbackPolicy, Field, Priority, Source};

pub async fn info_priority(
    path: &Path,
    priority: &Priority,
    fallback: &FallbackPolicy,
) -> Result<Option<ResourcepackInfo>, RpError> {
    let mut found = infos_priority(&[path], priority, fallback).await?;
    Ok(found.pop().flatten())
}

/// [`info_priority`] of many files, in their order: Modrinth is asked about all at once.
pub(super) async fn infos_priority(
    paths: &[&Path],
    priority: &Priority,
    fallback: &FallbackPolicy,
) -> Result<Vec<Option<ResourcepackInfo>>, RpError> {
    let local_allowed = priority.includes(Source::Local);
    let mut found = vec![None; paths.len()];

    for src in priority.sources() {
        let left: Vec<usize> = (0..paths.len()).filter(|&i| found[i].is_none()).collect();
        match src {
            Source::Local => {
                for i in left {
                    found[i] = super::info::info_from_file(paths[i]).ok();
                }
            }
            Source::Modrinth => {
                let asked: Vec<&Path> = left.iter().map(|&i| paths[i]).collect();
                let answers = match ask_modrinth(&asked).await {
                    Err(error) if !local_allowed => return Err(RpError::Modrinth(error)),
                    answers => answers.unwrap_or_default(),
                };
                for (i, mut info) in left.into_iter().zip(answers) {
                    if let Some(info) = &mut info
                        && local_allowed
                        && let Ok(local) = super::info::info_from_file(paths[i])
                    {
                        prefer_local(info, &local);
                        fill_missing(info, &local);
                    }
                    found[i] = info;
                }
            }
        }
    }

    for (info, path) in found.iter_mut().zip(paths) {
        if info.is_none() {
            *info = match fallback {
                FallbackPolicy::Skip => None,
                FallbackPolicy::Placeholder => Some(placeholder(path)?),
                FallbackPolicy::Fields(fields) => Some(fallback_fields(path, fields)?),
            };
        }
    }
    Ok(found)
}

fn prefer_local(target: &mut ResourcepackInfo, local: &ResourcepackInfo) {
    if local.description.is_some() {
        target.description = local.description.clone();
    }
    if local.pack_format.is_some() {
        target.pack_format = local.pack_format;
    }
    if local.supported_formats.is_some() {
        target.supported_formats = local.supported_formats.clone();
    }
    if local.icon.is_some() {
        target.icon = local.icon.clone();
    }
}

fn fill_missing(target: &mut ResourcepackInfo, local: &ResourcepackInfo) {
    if target.id.is_none() {
        target.id = local.id.clone();
    }
    if target.description.is_none() {
        target.description = local.description.clone();
    }
    if target.pack_format.is_none() {
        target.pack_format = local.pack_format;
    }
    if target.supported_formats.is_none() {
        target.supported_formats = local.supported_formats.clone();
    }
    if target.icon.is_none() {
        target.icon = local.icon.clone();
    }
}

fn placeholder(path: &Path) -> Result<ResourcepackInfo, RpError> {
    let filename = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let enabled = !filename.ends_with(".disabled");
    let stem = filename
        .strip_suffix(".disabled")
        .unwrap_or(&filename)
        .to_string();
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    Ok(ResourcepackInfo {
        path: path.to_path_buf(),
        filename: stem,
        enabled,
        size,
        ..Default::default()
    })
}

fn fallback_fields(path: &Path, fields: &[Field]) -> Result<ResourcepackInfo, RpError> {
    let mut info = placeholder(path)?;
    if let Ok(local) = super::info::info_from_file(path) {
        for f in fields {
            match f {
                Field::Id => info.id = local.id.clone(),
                Field::Description => info.description = local.description.clone(),
                Field::PackFormat => info.pack_format = local.pack_format,
                Field::SupportedFormats => info.supported_formats = local.supported_formats.clone(),
                Field::Icon => info.icon = local.icon.clone(),
                Field::Path | Field::Enabled | Field::Filename | Field::Size => {}
            }
        }
    }
    Ok(info)
}

#[cfg(feature = "modrinth")]
async fn ask_modrinth(paths: &[&Path]) -> Result<Vec<Option<ResourcepackInfo>>, String> {
    let answers = crate::extra::modrinth::identify(paths).await;
    let answers = answers.map_err(|e| e.to_string())?.into_iter().zip(paths);
    let info = answers.map(|(known, path)| known.map(|(_, project)| of_modrinth(path, project)));
    Ok(info.collect())
}

#[cfg(feature = "modrinth")]
fn of_modrinth(path: &Path, project: crate::extra::modrinth::Project) -> ResourcepackInfo {
    let filename = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let enabled = !filename.ends_with(".disabled");
    let stem = filename
        .strip_suffix(".disabled")
        .unwrap_or(&filename)
        .to_string();
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);

    ResourcepackInfo {
        path: path.to_path_buf(),
        filename: stem,
        enabled,
        size,
        id: Some(project.slug),
        description: Some(project.description),
        pack_format: None,
        supported_formats: None,
        icon: None,
    }
}

#[cfg(not(feature = "modrinth"))]
async fn ask_modrinth(_paths: &[&Path]) -> Result<Vec<Option<ResourcepackInfo>>, String> {
    Ok(Vec::new())
}
