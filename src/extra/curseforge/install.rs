//! Installing content into a directory, without an instance.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::blocked::BlockedFile;
use super::client::CurseForge;
use super::dto::{
    InstallParams, InstallResult, InstalledFile, Project, ProjectClass, ProjectFile, SkipReason,
    SkippedDependency,
};
use super::error::CurseForgeError;
use super::files::FileFilters;
use crate::core::disk::check_space;
use crate::core::download::temp_file;
use crate::core::safe_name;
use crate::core::version::install::sha1_file;
use crate::extra::content::{Fetched, Placing};

fn directory(class: Option<ProjectClass>, params: &InstallParams) -> Option<PathBuf> {
    if let Some(dir) = &params.install_dir {
        return Some(dir.clone());
    }
    let game = params.game_path.as_ref()?;
    Some(game.join(class?.directory()?))
}

impl InstallParams {
    fn filters(&self, class: Option<ProjectClass>) -> FileFilters {
        FileFilters {
            game_version: self.minecraft_version.clone(),
            // Other content does not depend on a loader
            loaders: match class {
                Some(ProjectClass::Mod) => self.loaders.clone(),
                _ => Vec::new(),
            },
            channel: self.channel,
        }
    }
}

pub(crate) fn copy_checked(
    from: &Path,
    dir: &Path,
    sha1: &str,
) -> Result<tempfile::TempPath, CurseForgeError> {
    let mut temp = temp_file(dir, false)?;
    std::io::copy(&mut std::fs::File::open(from)?, temp.as_file_mut())?;
    temp.as_file().sync_all()?;
    let temp = temp.into_temp_path();
    let actual = sha1_file(&temp).map_err(|e| std::io::Error::other(e.to_string()))?;
    if !actual.eq_ignore_ascii_case(sha1) {
        return Err(CurseForgeError::HashMismatch {
            expected: sha1.to_string(),
            actual,
        });
    }
    Ok(temp)
}

fn target_dir(project: &Project, params: &InstallParams) -> Result<PathBuf, CurseForgeError> {
    let class = project.class();
    if let Some(dir) = directory(class, params) {
        return Ok(dir);
    }
    if params.game_path.is_none() {
        return Err(CurseForgeError::InvalidArgument(
            "either install_dir or game_path is required".into(),
        ));
    }
    let kind = class.map_or("this content", ProjectClass::as_str);
    Err(CurseForgeError::UnsupportedContentType(format!(
        "{kind} requires an explicit install_dir"
    )))
}

impl CurseForge {
    /// Installs the newest file of a project that fits, or the one numbered `file`. What
    /// only a browser may download is named in `blocked`, unless it is in `downloads`.
    pub async fn install(
        &self,
        project: &Project,
        file: Option<u32>,
        params: &InstallParams,
    ) -> Result<InstallResult, CurseForgeError> {
        // Before anything is asked
        target_dir(project, params)?;
        let filters = params.filters(project.class());
        let file = match file {
            Some(id) => Some(self.file(project.id, id).await?),
            None => {
                let mut newest = self
                    .newest_files(std::slice::from_ref(project), &filters)
                    .await?;
                newest.remove(&project.id)
            }
        };
        let file = file.ok_or_else(|| {
            CurseForgeError::NoCompatibleFile(format!("{} for {}", project.slug, filters.wanted()))
        })?;
        self.install_file(project, file, params).await
    }

    /// [`CurseForge::install`] with a file that is known already: it is not asked about.
    pub async fn install_file(
        &self,
        project: &Project,
        file: ProjectFile,
        params: &InstallParams,
    ) -> Result<InstallResult, CurseForgeError> {
        let dir = target_dir(project, params)?;
        let mut result = InstallResult::default();
        let mut files = Vec::new();
        self.fetch_file(project, &file, &dir, params, &mut files, &mut result)
            .await?;
        if params.install_required_dependencies {
            self.dependencies(project, file, params, &mut files, &mut result)
                .await?;
        }
        let mut placing = Placing::new(params.overwrite);
        for (mut file, temp) in files {
            if let Some(temp) = temp {
                file.path = placing.place(temp, &file.path, Some(&file.sha1))?;
            }
            result.installed.push(file);
        }
        placing.keep();
        Ok(result)
    }

    /// Level by level, so that each level is a few requests.
    async fn dependencies(
        &self,
        project: &Project,
        file: ProjectFile,
        params: &InstallParams,
        files: &mut Vec<Fetched<InstalledFile>>,
        result: &mut InstallResult,
    ) -> Result<(), CurseForgeError> {
        let mut seen = HashSet::from([project.id]);
        let mut level = vec![file];
        while !level.is_empty() {
            let wanted: Vec<u32> = level
                .iter()
                .flat_map(|file| &file.dependencies)
                .filter(|dependency| dependency.is_required())
                .map(|dependency| dependency.mod_id)
                .filter(|id| seen.insert(*id))
                .collect();
            level = Vec::new();
            if wanted.is_empty() {
                break;
            }
            let projects = self.projects(&wanted).await?;
            let of_mods = params.filters(Some(ProjectClass::Mod));
            let of_others = params.filters(None);
            let each = projects.iter().map(|project| match project.class() {
                Some(ProjectClass::Mod) => (project, &of_mods),
                _ => (project, &of_others),
            });
            let newest = self.newest_of_each(&each.collect::<Vec<_>>()).await?;
            let newest = newest.into_iter().flatten().map(|file| (file.mod_id, file));
            let mut newest: HashMap<u32, ProjectFile> = newest.collect();
            for id in wanted {
                let found = projects.iter().find(|project| project.id == id);
                let mut skip = |reason| {
                    result.skipped.push(SkippedDependency {
                        project_id: id,
                        title: found.map(|p| p.name.clone()).unwrap_or_default(),
                        reason,
                    })
                };
                let Some(project) = found else {
                    skip(SkipReason::ProjectUnresolved);
                    continue;
                };
                let Some(dir) = directory(project.class(), params) else {
                    skip(SkipReason::UnsupportedContentType);
                    continue;
                };
                let Some(file) = newest.remove(&id) else {
                    skip(SkipReason::NoCompatibleFile);
                    continue;
                };
                self.fetch_file(project, &file, &dir, params, files, result)
                    .await?;
                level.push(file);
            }
        }
        Ok(())
    }

    async fn fetch_file(
        &self,
        project: &Project,
        file: &ProjectFile,
        dir: &Path,
        params: &InstallParams,
        files: &mut Vec<Fetched<InstalledFile>>,
        result: &mut InstallResult,
    ) -> Result<(), CurseForgeError> {
        if !safe_name(&file.file_name) {
            return Err(CurseForgeError::InvalidResponse(format!(
                "unsafe file name {:?}",
                file.file_name
            )));
        }
        let wanted = BlockedFile::of(project, file)?;
        let mut installed = InstalledFile {
            path: dir.join(&file.file_name),
            bytes: file.file_length,
            sha1: wanted.sha1.clone(),
            project_id: project.id,
            file_id: file.id,
        };
        let is_there = sha1_file(&installed.path).is_ok_and(|sha1| sha1 == wanted.sha1);
        if is_there {
            files.push((installed, None));
            return Ok(());
        }
        std::fs::create_dir_all(dir)?;
        check_space(dir, file.file_length)?;
        let temp = match (project.download_url(file), &params.downloads) {
            (Some(url), _) => {
                let (temp, bytes) = self.fetch(url, dir, &wanted.sha1).await?;
                installed.bytes = bytes;
                Some(temp)
            }
            (None, Some(downloads)) => {
                let found = wanted.find_in(downloads)?;
                let copied = found.map(|path| copy_checked(&path, dir, &wanted.sha1));
                copied.transpose()?
            }
            (None, None) => None,
        };
        match temp {
            Some(temp) => files.push((installed, Some(temp))),
            None => result.blocked.push(wanted),
        }
        Ok(())
    }
}
