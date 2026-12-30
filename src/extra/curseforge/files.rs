use super::client::CurseForge;
use super::dto::{Data, FORGE, Paged, ProjectFile, ReleaseType};
use super::error::CurseForgeError;
use super::search::{MAX_PAGE_SIZE, MAX_RESULTS, loader_numbers, page_range};
use crate::extra::content::release;

const BATCH: usize = 1000;

/// What the files have to fit. An empty filter fits all.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct FileFilters {
    pub game_version: Option<String>,
    /// One of these is enough; a release with several builds is taken for the first.
    pub loaders: Vec<String>,
    /// The least stable releases to take.
    pub channel: ReleaseType,
}

impl Default for FileFilters {
    fn default() -> Self {
        Self {
            game_version: None,
            loaders: Vec::new(),
            channel: ReleaseType::Alpha,
        }
    }
}

impl FileFilters {
    pub(crate) fn fits(&self, file: &ProjectFile) -> bool {
        let game = self.game_version.as_deref();
        file.is_usable()
            && file.channel() <= self.channel
            && game.is_none_or(|game| file.supports_game_version(game))
            && (self.loaders.is_empty() || self.loaders.iter().any(|l| file.supports_loader(l)))
    }

    pub(crate) fn wanted(&self) -> String {
        let game = self.game_version.as_deref().unwrap_or("of any version");
        match self.loaders.join(", ") {
            loaders if loaders.is_empty() => format!("Minecraft {game}"),
            loaders => format!("Minecraft {game} with {loaders}"),
        }
    }

    /// The build of the release `chosen` for the first loader, if `files` has one.
    pub(super) fn preferred<'a>(
        &self,
        files: &'a [ProjectFile],
        chosen: &'a ProjectFile,
    ) -> &'a ProjectFile {
        let is_other = |loader: &&String| !chosen.supports_loader(loader);
        let Some(loader) = self.loaders.first().filter(is_other) else {
            return chosen;
        };
        // There is no version number, and one of the names can be the same for all releases
        let names = |f: &ProjectFile| [&f.display_name, &f.file_name].map(|name| release(name));
        let wanted = names(chosen);
        let is_build = |f: &&ProjectFile| {
            f.mod_id == chosen.mod_id
                && f.supports_loader(loader)
                && self.fits(f)
                && names(f) == wanted
        };
        files.iter().find(is_build).unwrap_or(chosen)
    }
}

/// The numbers grow with time.
pub(super) fn sort_newest_first(files: &mut Vec<ProjectFile>) {
    files.sort_by(|a, b| (&b.file_date, b.id).cmp(&(&a.file_date, a.id)));
    files.dedup_by_key(|file| file.id);
}

impl CurseForge {
    pub async fn file(&self, project: u32, file: u32) -> Result<ProjectFile, CurseForgeError> {
        let path = format!("/v1/mods/{project}/files/{file}");
        let found: Data<ProjectFile> = self.get(&path, &[]).await?;
        Ok(found.data)
    }

    /// Many files of any projects at once. Those that are not there are absent.
    pub async fn files(&self, ids: &[u32]) -> Result<Vec<ProjectFile>, CurseForgeError> {
        let mut all = Vec::new();
        for batch in ids.chunks(BATCH) {
            let body = serde_json::json!({ "fileIds": batch });
            let found: Data<Vec<ProjectFile>> = self.post("/v1/mods/files", &body).await?;
            all.extend(found.data);
        }
        Ok(all)
    }

    /// The files that fit, newest first.
    pub async fn project_files(
        &self,
        project: u32,
        filters: &FileFilters,
    ) -> Result<Vec<ProjectFile>, CurseForgeError> {
        let loaders = match &loader_numbers(&filters.loaders)?[..] {
            [] => vec![None],
            // Asked about Forge, the site can leave out the files that name no loader
            numbers if numbers.contains(&FORGE) => vec![None],
            numbers => numbers.iter().copied().map(Some).collect(),
        };
        let mut all = Vec::new();
        for loader in loaders {
            for page in 1..=MAX_RESULTS / MAX_PAGE_SIZE {
                let (index, size) = page_range(page, MAX_PAGE_SIZE)?;
                let mut query = vec![("index", index.to_string()), ("pageSize", size.to_string())];
                let game = filters.game_version.clone();
                query.extend(game.map(|game| ("gameVersion", game)));
                query.extend(loader.map(|loader| ("modLoaderType", loader.to_string())));
                let path = format!("/v1/mods/{project}/files");
                let found: Paged<ProjectFile> = self.get(&path, &query).await?;
                let got = found.data.len() as u64;
                all.extend(found.data);
                if got == 0 || u64::from(index) + got >= found.pagination.total_count {
                    break;
                }
            }
        }
        all.retain(|file| file.mod_id == project && filters.fits(file));
        sort_newest_first(&mut all);
        Ok(all)
    }

    /// HTML written by the author.
    pub async fn changelog(&self, project: u32, file: u32) -> Result<String, CurseForgeError> {
        let path = format!("/v1/mods/{project}/files/{file}/changelog");
        let found: Data<String> = self.get(&path, &[]).await?;
        Ok(found.data)
    }
}
