//! What the files of a manifest are, and where they come from.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::extra::curseforge::{
    BlockedFile, CurseForge, CurseForgeError, Project, ProjectClass, ProjectFile, find_downloaded,
};
use crate::extra::instances::Skipped;
use crate::extra::instances::pack::{Awaited, PackFile, Place};
use crate::extra::modrinth::MrpackFile;

#[derive(Debug, Default)]
pub(in crate::extra::instances) struct Resolved {
    pub files: Vec<PackFile>,
    /// Those that only a browser may download, and that are not on this computer.
    pub blocked: Vec<(BlockedFile, PackFile)>,
    pub gone: Vec<Awaited>,
    pub left_out: Vec<Skipped>,
}

impl Resolved {
    /// Takes the blocked files that are in one of `dirs`.
    pub fn look_in(&mut self, dirs: &[PathBuf]) -> std::io::Result<()> {
        for dir in dirs {
            if self.blocked.is_empty() {
                break;
            }
            let files: Vec<BlockedFile> = self.blocked.iter().map(|(b, _)| b.clone()).collect();
            let found = find_downloaded(dir, &files)
                .map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", dir.display())))?;
            let blocked = std::mem::take(&mut self.blocked);
            for ((file, mut packed), place) in blocked.into_iter().zip(found) {
                match place {
                    Some(place) => {
                        packed.place = Place::Here(place);
                        self.files.push(packed);
                    }
                    None => self.blocked.push((file, packed)),
                }
            }
        }
        Ok(())
    }
}

fn directory(project: &Project, file: &ProjectFile) -> Option<&'static str> {
    match project.class() {
        Some(ProjectClass::Datapack) => Some("datapacks"),
        Some(ProjectClass::World | ProjectClass::Modpack) => None,
        Some(class) if class.directory().is_some() => class.directory(),
        _ => file.file_name.ends_with(".jar").then_some("mods"),
    }
}

fn path(directory: &str, file: &ProjectFile, required: bool) -> Result<String, CurseForgeError> {
    let name = &file.file_name;
    if !crate::core::safe_name(name) || name.starts_with('.') {
        return Err(CurseForgeError::InvalidResponse(format!(
            "unsafe file name {name:?}"
        )));
    }
    // As if the player had switched it off
    let off = !required && (name.ends_with(".jar") || name.ends_with(".zip"));
    let ending = if off { ".disabled" } else { "" };
    Ok(format!("{directory}/{name}{ending}"))
}

/// Asks about all files with two requests.
pub(in crate::extra::instances) async fn resolve(
    client: &CurseForge,
    wanted: &[Awaited],
    downloads: Option<&Path>,
) -> Result<Resolved, CurseForgeError> {
    let mut resolved = Resolved::default();
    if wanted.is_empty() {
        return Ok(resolved);
    }
    let ids: Vec<u32> = wanted.iter().map(|one| one.id.file).collect();
    let known = client.files(&ids).await?;
    let known: HashMap<u32, &ProjectFile> = known.iter().map(|file| (file.id, file)).collect();
    let mut seen = HashSet::new();
    let ids = wanted.iter().map(|one| one.id.project);
    let ids: Vec<u32> = ids.filter(|id| seen.insert(*id)).collect();
    let projects = client.projects(&ids).await?;
    let projects: HashMap<u32, &Project> = projects.iter().map(|p| (p.id, p)).collect();

    let mut paths = HashSet::new();
    for one in wanted {
        let file = known.get(&one.id.file);
        let file = file.filter(|file| file.mod_id == one.id.project);
        let (Some(file), Some(project)) = (file, projects.get(&one.id.project)) else {
            resolved.gone.push(*one);
            continue;
        };
        let name = format!("{} ({})", project.name, file.file_name);
        let Some(directory) = directory(project, file) else {
            resolved.left_out.push(Skipped::UnknownKind(name));
            continue;
        };
        let Some(sha1) = file.sha1() else {
            resolved.left_out.push(Skipped::NoHash(name));
            continue;
        };
        let path = path(directory, file, one.required)?;
        if !paths.insert(path.to_ascii_lowercase()) {
            resolved.left_out.push(Skipped::SameName(name));
            continue;
        }
        let address = project.download_url(file);
        let packed = PackFile {
            file: MrpackFile {
                path,
                downloads: address.map(str::to_string).into_iter().collect(),
                size: Some(file.file_length),
                sha1,
                sha256: None,
                sha512: None,
                optional: !one.required,
            },
            curseforge: Some(one.id),
            mods: Vec::new(),
            place: match address {
                Some(_) => Place::Address,
                None => Place::BrowserOnly,
            },
        };
        match address {
            Some(_) => resolved.files.push(packed),
            None => {
                let blocked = BlockedFile::of(project, file)?;
                resolved.blocked.push((blocked, packed));
            }
        }
    }
    let downloads: Vec<PathBuf> = downloads.map(Path::to_path_buf).into_iter().collect();
    resolved.look_in(&downloads)?;
    Ok(resolved)
}
