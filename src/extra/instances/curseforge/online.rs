//! Modpacks on CurseForge: one by its name, and updates of instances.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::core::disk::check_space;
use crate::extra::curseforge::{
    BlockedFile, CurseForge, CurseForgeError, FileFilters, Project, ProjectClass, ProjectFile,
    ReleaseType, checked_sha1,
};
use crate::extra::instances::pack::{installed_print, is_later};
use crate::extra::instances::{InstanceError, Instances, Loader, PackError};

/// What there is for the modpack of an instance, see [`Instances::curseforge_updates`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct CurseForgePackUpdates {
    pub project: Project,
    pub current: ProjectFile,
    /// The version of the instance.
    pub minecraft: String,
    /// The newest one for `minecraft`, if it is newer than `current`.
    pub update: Option<ProjectFile>,
    /// The newest one of all if it is for a later Minecraft version. Worlds played in
    /// it cannot go back.
    pub later_minecraft: Option<ProjectFile>,
}

/// Finds a file of a modpack by the name or number of its project: `wanted` by the number
/// or name of the file, else the newest one that is at least as stable as `channel`.
pub async fn find_curseforge_pack(
    client: &CurseForge,
    id_or_slug: &str,
    wanted: Option<&str>,
    channel: ReleaseType,
) -> Result<(Project, ProjectFile), PackError> {
    let project = client
        .find_project(id_or_slug, Some(ProjectClass::Modpack))
        .await?;
    if project.class() != Some(ProjectClass::Modpack) {
        let kind = project.class().map_or("project", ProjectClass::as_str);
        return Err(PackError::NotAModpack {
            title: project.name,
            kind: kind.to_string(),
        });
    }
    let mut filters = FileFilters::default();
    let found = match wanted {
        None => {
            filters.channel = channel;
            let one = std::slice::from_ref(&project);
            client
                .newest_files(one, &filters)
                .await?
                .remove(&project.id)
        }
        Some(wanted) => match wanted.parse() {
            Ok(id) => Some(client.file(project.id, id).await?),
            Err(_) => {
                let all = client.project_files(project.id, &filters).await?;
                all.into_iter()
                    .find(|file| file.display_name == wanted || file.file_name == wanted)
            }
        },
    };
    match found {
        Some(file) => Ok((project, file)),
        None => Err(PackError::NoSuchVersion {
            title: project.name,
            wanted: wanted.map(str::to_string),
        }),
    }
}

/// Downloads and checks a file of a modpack as `dir/pack.zip`, or finds it in `downloads`
/// if only a browser may download it. Keep it until [`Instances::apply_pack`] is done.
pub async fn download_curseforge_pack(
    client: &CurseForge,
    project: &Project,
    file: &ProjectFile,
    dir: &Path,
    downloads: Option<&Path>,
) -> Result<PathBuf, PackError> {
    // Else only found out after the download
    let loaders = file.loaders();
    let known = |name: &&str| Loader::ALL.iter().any(|loader| loader.id() == *name);
    if !loaders.is_empty() && !loaders.iter().any(known) {
        return Err(InstanceError::UnsupportedLoader(loaders.join(", ")).into());
    }
    if let Some(url) = project.download_url(file) {
        check_space(dir, file.file_length).map_err(PackError::io(dir))?;
        let path = dir.join("pack.zip");
        client.download(url, &path, &checked_sha1(file)?).await?;
        return Ok(path);
    }
    let blocked = BlockedFile::of(project, file)?;
    if let Some(downloads) = downloads
        && let Some(path) = blocked
            .find_in(downloads)
            .map_err(PackError::io(downloads))?
    {
        return Ok(path);
    }
    Err(CurseForgeError::Blocked(Box::new(blocked)).into())
}

impl Instances {
    /// Asks CurseForge about the modpacks of many instances, by the fingerprints of their
    /// `.zip` files. Other instances and packs that CurseForge does not know are left out.
    pub async fn curseforge_updates(
        &self,
        client: &CurseForge,
        names: &[String],
        channel: ReleaseType,
    ) -> Result<BTreeMap<String, CurseForgePackUpdates>, PackError> {
        let (mut instances, mut prints) = (Vec::new(), Vec::new());
        for name in names {
            let Ok(instance) = self.get(name) else {
                continue;
            };
            if let Ok(print) = installed_print(name, &instance.dir) {
                instances.push((instance, print.sha1.clone()));
                prints.push(print);
            }
        }
        let mut all = BTreeMap::new();
        if prints.is_empty() {
            return Ok(all);
        }
        let found = client.identify(&prints).await?;
        let ids: Vec<u32> = found.values().map(|found| found.id).collect();
        if ids.is_empty() {
            return Ok(all);
        }
        let projects = client.projects(&ids).await?;
        let mut packs = Vec::new();
        for (instance, sha1) in instances {
            let known = found.get(&sha1);
            let project = known.and_then(|known| projects.iter().find(|p| p.id == known.id));
            let (Some(known), Some(project)) = (known, project) else {
                continue;
            };
            let current = &known.file;
            let minecraft = instance.config.version_id.unwrap_or_default();
            let filters = FileFilters {
                game_version: Some(minecraft.clone()),
                loaders: current.loaders().iter().map(|l| l.to_string()).collect(),
                channel,
            };
            let of_any_game = FileFilters {
                game_version: None,
                ..filters.clone()
            };
            packs.push((
                instance.name,
                current,
                minecraft,
                project,
                [filters, of_any_game],
            ));
        }
        let wanted = packs.iter().flat_map(|(_, _, _, project, filters)| {
            let project: &Project = project;
            filters.iter().map(move |filters| (project, filters))
        });
        let wanted: Vec<_> = wanted.collect();
        let mut newest = client.newest_of_each(&wanted).await?.into_iter();
        for (name, current, minecraft, project, _) in packs {
            let mut next = || newest.next().flatten();
            let (update, later) = (next(), next());
            // The newest of a more stable channel can be the older one
            let newer = |file: &ProjectFile| file.file_date > current.file_date;
            let updates = CurseForgePackUpdates {
                project: project.clone(),
                current: current.clone(),
                update: update.filter(newer),
                later_minecraft: later
                    .filter(|file| is_later(&file.minecraft_versions(), &minecraft)),
                minecraft,
            };
            all.insert(name, updates);
        }
        Ok(all)
    }

    /// The same for one instance, with the reason if there is no answer.
    pub async fn curseforge_update(
        &self,
        client: &CurseForge,
        name: &str,
        channel: ReleaseType,
    ) -> Result<CurseForgePackUpdates, PackError> {
        installed_print(name, &self.get(name)?.dir)?;
        let mut found = self
            .curseforge_updates(client, &[name.to_string()], channel)
            .await?;
        found
            .remove(name)
            .ok_or_else(|| PackError::NotOnCurseForge(name.to_string()))
    }
}
