use std::path::Path;

use super::dto::ModInfo;
use super::error::ModError;
use super::source::{FallbackPolicy, Field, Priority, Source};

pub async fn info_priority(
    path: &Path,
    priority: &Priority,
    fallback: &FallbackPolicy,
) -> Result<Option<ModInfo>, ModError> {
    let mut found = infos_priority(&[path], priority, fallback).await?;
    Ok(found.pop().flatten())
}

/// [`info_priority`] of many files, in their order: Modrinth is asked about all at once.
pub(super) async fn infos_priority(
    paths: &[&Path],
    priority: &Priority,
    fallback: &FallbackPolicy,
) -> Result<Vec<Option<ModInfo>>, ModError> {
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
                    Err(error) if !local_allowed => return Err(ModError::Modrinth(error)),
                    answers => answers.unwrap_or_default(),
                };
                for (i, mut info) in left.into_iter().zip(answers) {
                    if let Some(info) = &mut info
                        && local_allowed
                        && let Ok(local) = super::info::info_from_file(paths[i])
                    {
                        prefer_local_for_identity(info, &local);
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

fn prefer_local_for_identity(target: &mut ModInfo, local: &ModInfo) {
    if local.version.is_some() {
        target.version = local.version.clone();
    }
    if local.loader.is_some() {
        target.loader = local.loader;
    }
    if local.minecraft.is_some() {
        target.minecraft = local.minecraft.clone();
    }
}

fn fill_missing(target: &mut ModInfo, local: &ModInfo) {
    if target.id.is_none() {
        target.id = local.id.clone();
    }
    if target.name.is_none() {
        target.name = local.name.clone();
    }
    if target.description.is_none() {
        target.description = local.description.clone();
    }
    if target.authors.is_none() {
        target.authors = local.authors.clone();
    }
    if target.license.is_none() {
        target.license = local.license.clone();
    }
    if target.icon.is_none() {
        target.icon = local.icon.clone();
    }
    if target.dependencies.is_empty() {
        target.dependencies = local.dependencies.clone();
    }
}

fn placeholder(path: &Path) -> Result<ModInfo, ModError> {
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
    Ok(ModInfo {
        path: path.to_path_buf(),
        filename: stem,
        enabled,
        size,
        ..Default::default()
    })
}

fn fallback_fields(path: &Path, fields: &[Field]) -> Result<ModInfo, ModError> {
    let mut info = placeholder(path)?;
    if let Ok(local) = super::info::info_from_file(path) {
        for f in fields {
            match f {
                Field::Id => info.id = local.id.clone(),
                Field::Name => info.name = local.name.clone(),
                Field::Version => info.version = local.version.clone(),
                Field::Description => info.description = local.description.clone(),
                Field::Authors => info.authors = local.authors.clone(),
                Field::License => info.license = local.license.clone(),
                Field::Minecraft => info.minecraft = local.minecraft.clone(),
                Field::Dependencies => info.dependencies = local.dependencies.clone(),
                Field::Icon => info.icon = local.icon.clone(),
                Field::Loader => info.loader = local.loader,
                Field::Path | Field::Enabled | Field::Filename | Field::Size | Field::FabricApi => {
                }
            }
        }
    }
    Ok(info)
}

#[cfg(feature = "modrinth")]
async fn ask_modrinth(paths: &[&Path]) -> Result<Vec<Option<ModInfo>>, String> {
    let answers = crate::extra::modrinth::identify(paths).await;
    let answers = answers.map_err(|e| e.to_string())?.into_iter().zip(paths);
    let info = answers
        .map(|(known, path)| known.map(|(version, project)| of_modrinth(path, version, project)));
    Ok(info.collect())
}

#[cfg(feature = "modrinth")]
fn of_modrinth(
    path: &Path,
    version: crate::extra::modrinth::Version,
    project: crate::extra::modrinth::Project,
) -> ModInfo {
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

    let minecraft = Some(version.game_versions).filter(|v| !v.is_empty());
    let loader = version.loaders.first().and_then(|l| match l.as_str() {
        "fabric" => Some(super::dto::ModLoader::Fabric),
        "quilt" => Some(super::dto::ModLoader::Quilt),
        "neoforge" => Some(super::dto::ModLoader::NeoForge),
        "forge" => Some(super::dto::ModLoader::Forge),
        _ => None,
    });

    ModInfo {
        path: path.to_path_buf(),
        filename: stem,
        enabled,
        size,
        id: Some(project.slug),
        name: Some(project.title),
        version: Some(version.version_number),
        description: Some(project.description),
        authors: None,
        license: project.license.map(|l| l.name),
        minecraft,
        loader,
        icon: None,
        dependencies: Vec::new(),
    }
}

#[cfg(not(feature = "modrinth"))]
async fn ask_modrinth(_paths: &[&Path]) -> Result<Vec<Option<ModInfo>>, String> {
    Ok(Vec::new())
}
