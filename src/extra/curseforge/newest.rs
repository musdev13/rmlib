//! The newest files of many projects with few requests.

use std::collections::HashMap;

use super::client::CurseForge;
use super::dto::{FORGE, FileIndex, Project, ProjectFile, ReleaseType, loader_number};
use super::error::CurseForgeError;
use super::files::FileFilters;

#[derive(Debug, PartialEq, Eq)]
enum Listed {
    File(u32),
    /// The list of the project names only a less stable one: another may be behind it.
    Ask,
    No,
}

fn listed(project: &Project, filters: &FileFilters) -> Listed {
    if project.latest_files_indexes.is_empty() {
        return Listed::Ask;
    }
    let loaders = filters.loaders.iter();
    let numbers: Vec<u32> = loaders.filter_map(|l| loader_number(l)).collect();
    let game = filters.game_version.as_ref();
    let fits = |index: &&FileIndex| {
        let loader = index.mod_loader.filter(|loader| *loader != 0);
        game.is_none_or(|game| index.game_version == *game)
            && (filters.loaders.is_empty() || numbers.contains(&loader.unwrap_or(FORGE)))
    };
    let fitting: Vec<_> = project.latest_files_indexes.iter().filter(fits).collect();
    let stable = fitting
        .iter()
        .filter(|index| ReleaseType::from_number(index.release_type) <= filters.channel);
    match stable.map(|index| index.file_id).max() {
        Some(id) => Listed::File(id),
        None if fitting.is_empty() => Listed::No,
        None => Listed::Ask,
    }
}

impl CurseForge {
    /// The newest fitting file of each project. Projects without one are absent.
    pub async fn newest_files(
        &self,
        projects: &[Project],
        filters: &FileFilters,
    ) -> Result<HashMap<u32, ProjectFile>, CurseForgeError> {
        let wanted: Vec<_> = projects.iter().map(|project| (project, filters)).collect();
        let newest = self.newest_of_each(&wanted).await?.into_iter().flatten();
        Ok(newest.map(|file| (file.mod_id, file)).collect())
    }

    /// The same with filters for each project, in their order.
    pub(crate) async fn newest_of_each(
        &self,
        projects: &[(&Project, &FileFilters)],
    ) -> Result<Vec<Option<ProjectFile>>, CurseForgeError> {
        let mut ids = vec![None; projects.len()];
        let mut ask = Vec::new();
        let mut wanted = Vec::new();
        for (at, (project, filters)) in projects.iter().enumerate() {
            let mut first = (*filters).clone();
            first.loaders.truncate(1);
            match (listed(project, filters), listed(project, &first)) {
                (Listed::File(_), Listed::Ask) | (Listed::Ask, _) => ask.push(at),
                (Listed::File(id), build) => {
                    ids[at] = Some(id);
                    wanted.push(id);
                    if let Listed::File(build) = build
                        && build != id
                    {
                        wanted.push(build);
                    }
                }
                (Listed::No, _) => {}
            }
        }
        wanted.sort_unstable();
        wanted.dedup();
        let files = self.files(&wanted).await?;
        let mut newest = vec![None; projects.len()];
        for (at, id) in ids.into_iter().enumerate() {
            let Some(id) = id else {
                continue;
            };
            let (project, filters) = projects[at];
            // The answer is checked, and asked again the long way if it does not fit
            let fits = |f: &&ProjectFile| f.id == id && f.mod_id == project.id && filters.fits(f);
            match files.iter().find(fits) {
                Some(file) => newest[at] = Some(filters.preferred(&files, file).clone()),
                None => ask.push(at),
            }
        }
        for at in ask {
            let (project, filters) = projects[at];
            let found = self.project_files(project.id, filters).await?;
            let file = found.first().map(|file| filters.preferred(&found, file));
            newest[at] = file.cloned();
        }
        Ok(newest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_a_project_answers_when_it_can() {
        let index = |file_id, game: &str, release_type, mod_loader| FileIndex {
            game_version: game.into(),
            file_id,
            release_type,
            mod_loader,
            ..Default::default()
        };
        let mut project = Project::default();
        let mut filters = FileFilters {
            game_version: Some("1.21.1".into()),
            loaders: vec!["fabric".into()],
            channel: ReleaseType::Release,
        };
        assert_eq!(listed(&project, &filters), Listed::Ask);
        project.latest_files_indexes = vec![
            index(9, "1.21.1", 2, Some(4)),
            index(8, "1.21.1", 1, Some(6)),
            index(7, "1.20.1", 1, Some(4)),
            index(6, "1.21.1", 1, None),
        ];
        assert_eq!(listed(&project, &filters), Listed::Ask);
        filters.channel = ReleaseType::Beta;
        assert_eq!(listed(&project, &filters), Listed::File(9));
        filters.loaders = vec!["quilt".into()];
        assert_eq!(listed(&project, &filters), Listed::No);
        filters.loaders = vec!["forge".into()];
        assert_eq!(listed(&project, &filters), Listed::File(6));
        filters.loaders = vec!["neoforge".into(), "fabric".into()];
        filters.channel = ReleaseType::Release;
        assert_eq!(listed(&project, &filters), Listed::File(8));
        filters.loaders.clear();
        assert_eq!(listed(&project, &filters), Listed::File(8));
    }
}
