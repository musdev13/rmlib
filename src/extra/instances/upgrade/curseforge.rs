//! The files that Modrinth does not know, asked of CurseForge.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::dto::{
    Download, ModSource, ModUpgrade, NewMod, OtherLoaderDependency, Problem, SkippedMod,
    UpgradeKind, UpgradePlan,
};
use super::error::UpgradeError;
use super::plan::{
    DISABLED, Final, Jar, Target, drop_collisions, finals, incompatibilities, is_kind, jars, key,
};
use crate::extra::curseforge::{
    BlockedFile, CurseForge, CurseForgeError, Dependency, FileFilters, FingerprintMatch, LOADERS,
    Print, Project, ProjectClass, ProjectFile, ReleaseType,
};
use crate::extra::instances::Instances;
use crate::extra::modrinth::dto::VersionDependency;
use crate::extra::modrinth::{Version, VersionType};

#[derive(Clone)]
pub(super) struct Asker {
    pub client: CurseForge,
    downloads: Option<PathBuf>,
}

/// What CurseForge told about the files of a folder.
pub(super) struct Asked {
    asker: Asker,
    dir: PathBuf,
    target: Target,
    filters: FileFilters,
    /// By SHA-1.
    known: HashMap<String, FingerprintMatch>,
    /// The files in `known`.
    names: HashSet<String>,
    /// The new and enabled files, by the names they get.
    changed: Vec<(String, ProjectFile)>,
    pub blocked: Vec<BlockedFile>,
}

#[derive(Default)]
pub(super) struct News {
    pub upgrades: Vec<(ModUpgrade, Version)>,
    pub up_to_date: Vec<String>,
    pub skipped: Vec<SkippedMod>,
}

#[derive(Default)]
pub(super) struct Needed {
    pub added: Vec<NewMod>,
    pub other_loaders: Vec<OtherLoaderDependency>,
}

enum Choice {
    Take(String, Download),
    Browser(BlockedFile),
    Unusable,
}

/// The projects of both sites are compared, so these have a mark.
fn mark(id: u32) -> String {
    format!("cf:{id}")
}

fn name_of(file: &ProjectFile) -> String {
    let name = match file.display_name.trim() {
        "" => &file.file_name,
        name => name,
    };
    name.to_string()
}

/// In the form of Modrinth, for the checks that both share. What it requires is followed
/// apart: Modrinth cannot be asked about it.
fn version_of(project: u32, file: &ProjectFile) -> Version {
    let incompatible = file.dependencies.iter().filter(|d| d.is_incompatible());
    let dependency = |d: &Dependency| VersionDependency {
        project_id: Some(mark(d.mod_id)),
        dependency_type: "incompatible".into(),
        ..Default::default()
    };
    Version {
        id: mark(file.id),
        project_id: mark(project),
        version_number: name_of(file),
        version_type: file.channel().as_str().into(),
        date_published: file.file_date.clone(),
        game_versions: file
            .minecraft_versions()
            .iter()
            .map(|v| v.to_string())
            .collect(),
        loaders: file.loaders().iter().map(|l| l.to_string()).collect(),
        dependencies: incompatible.map(dependency).collect(),
        ..Default::default()
    }
}

fn channel(target: &Target) -> ReleaseType {
    match target.channels.last() {
        Some(VersionType::Alpha) => ReleaseType::Alpha,
        Some(VersionType::Beta) => ReleaseType::Beta,
        _ => ReleaseType::Release,
    }
}

impl Asker {
    pub fn new(client: &CurseForge, downloads: Option<&Path>) -> Self {
        Self {
            client: client.clone(),
            downloads: downloads.map(Path::to_path_buf),
        }
    }

    async fn identify(
        &self,
        dir: &Path,
        jars: impl Iterator<Item = &Jar>,
    ) -> Result<HashMap<String, FingerprintMatch>, UpgradeError> {
        let mut prints = Vec::new();
        for jar in jars {
            let path = dir.join(&jar.name);
            prints.push(Print::of(&path, &jar.sha1).map_err(UpgradeError::io(&path))?);
        }
        Ok(self.client.identify(&prints).await?)
    }

    /// Asks about the files that are not in `current`.
    pub async fn ask(
        &self,
        dir: &Path,
        target: &Target,
        jars: &[Jar],
        current: &HashMap<String, Version>,
    ) -> Result<Asked, UpgradeError> {
        let unknown = jars.iter().filter(|jar| !current.contains_key(&jar.sha1));
        let known = self.identify(dir, unknown).await?;
        let names = jars.iter().filter(|jar| known.contains_key(&jar.sha1));
        let filters = FileFilters {
            game_version: Some(target.game_version.clone()),
            // Packs and shaders have none on CurseForge
            loaders: match target.kind {
                UpgradeKind::Mods => target.loaders.clone(),
                _ => Vec::new(),
            },
            channel: channel(target),
        };
        Ok(Asked {
            names: names.map(|jar| jar.name.clone()).collect(),
            asker: self.clone(),
            dir: dir.to_path_buf(),
            target: target.clone(),
            filters,
            known,
            changed: Vec::new(),
            blocked: Vec::new(),
        })
    }
}

impl Asked {
    pub fn is_known(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    pub fn add_versions(&self, current: &mut HashMap<String, Version>) {
        let known = self.known.iter();
        current.extend(known.map(|(sha1, k)| (sha1.clone(), version_of(k.id, &k.file))));
    }

    fn choose(&self, project: &Project, file: &ProjectFile) -> Result<Choice, UpgradeError> {
        let name = &file.file_name;
        let Some(sha1) = file.sha1() else {
            return Ok(Choice::Unusable);
        };
        let usable = crate::core::safe_name(name) && !name.starts_with('.');
        if !usable || !is_kind(name, self.target.kind) {
            return Ok(Choice::Unusable);
        }
        let mut download = Download {
            url: String::new(),
            sha1,
            sha512: None,
            size: file.file_length,
            here: None,
        };
        if let Some(url) = project.download_url(file) {
            download.url = url.to_string();
            return Ok(Choice::Take(name.clone(), download));
        }
        let blocked = BlockedFile::of(project, file)?;
        if let Some(dir) = &self.asker.downloads {
            download.here = blocked.find_in(dir).map_err(UpgradeError::io(dir))?;
        }
        Ok(match download.here {
            Some(_) => Choice::Take(name.clone(), download),
            None => Choice::Browser(blocked),
        })
    }

    fn upgrade(
        &mut self,
        jar: &Jar,
        project: u32,
        new: &ProjectFile,
        name: String,
        download: Download,
    ) -> (ModUpgrade, Version) {
        let ending = if jar.enabled { "" } else { DISABLED };
        if jar.enabled {
            self.changed.push((name.clone(), new.clone()));
        }
        let old = self.known.get(&jar.sha1);
        let upgrade = ModUpgrade {
            file: jar.name.clone(),
            new_file: format!("{name}{ending}"),
            enabled: jar.enabled,
            project_id: project.to_string(),
            from_version: old.map(|old| name_of(&old.file)).unwrap_or_default(),
            to_version: name_of(new),
            source: ModSource::CurseForge,
            old_sha1: jar.sha1.clone(),
            download,
        };
        (upgrade, version_of(project, new))
    }

    pub async fn upgrades(
        &mut self,
        jars: &[Jar],
        selected: &HashSet<String>,
    ) -> Result<News, UpgradeError> {
        let mut news = News::default();
        let wanted = jars.iter().filter(|jar| selected.contains(&jar.name));
        let wanted = wanted.filter_map(|jar| Some((jar, self.known.get(&jar.sha1)?.clone())));
        let wanted: Vec<(&Jar, FingerprintMatch)> = wanted.collect();
        if wanted.is_empty() {
            return Ok(news);
        }
        let mut seen = HashSet::new();
        let ids = wanted.iter().map(|(_, old)| old.id);
        let ids: Vec<u32> = ids.filter(|id| seen.insert(*id)).collect();
        let projects = self.asker.client.projects(&ids).await?;
        let newest = self.asker.client.newest_files(&projects, &self.filters);
        let newest = newest.await?;
        let installed: HashSet<u32> = self.known.values().map(|k| k.file.id).collect();
        let mut any_channel = self.filters.clone();
        any_channel.channel = ReleaseType::Alpha;
        for (jar, old) in wanted {
            let mut skip = |reason: String| {
                news.skipped.push(SkippedMod {
                    file: jar.name.clone(),
                    reason,
                })
            };
            if !seen.remove(&old.id) {
                skip("another file of the same project".into());
                continue;
            }
            let Some(project) = projects.iter().find(|project| project.id == old.id) else {
                skip("its project is not on CurseForge any more".into());
                continue;
            };
            let new = newest.get(&old.id);
            let new = new.filter(|n| n.id != old.file.id && n.file_date > old.file.file_date);
            let Some(new) = new else {
                if any_channel.fits(&old.file) {
                    news.up_to_date.push(jar.name.clone());
                } else {
                    skip(format!("no newer version for {}", self.filters.wanted()));
                }
                continue;
            };
            if installed.contains(&new.id) {
                skip(format!("{} is already installed", name_of(new)));
                continue;
            }
            match self.choose(project, new)? {
                Choice::Take(_, download) if download.sha1 == jar.sha1 => {
                    news.up_to_date.push(jar.name.clone());
                }
                Choice::Take(name, download) => {
                    let upgrade = self.upgrade(jar, old.id, new, name, download);
                    news.upgrades.push(upgrade);
                }
                Choice::Browser(blocked) => self.blocked.push(blocked),
                Choice::Unusable => {
                    let extension = self.target.kind.extension();
                    skip(format!("{} has no usable {extension}", name_of(new)));
                }
            }
        }
        Ok(news)
    }

    /// Follows what the changed files require, level by level, and adds what is missing.
    pub async fn dependencies(
        &mut self,
        jars: &[Jar],
        mods: &mut Vec<Final>,
        taken: &mut HashSet<String>,
        problems: &mut Vec<Problem>,
    ) -> Result<Needed, UpgradeError> {
        let mut needed = Needed::default();
        let mut level = std::mem::take(&mut self.changed);
        level.retain(|(name, _)| mods.iter().any(|m| m.changed && m.file == *name));
        let new = level.iter();
        let new = new.map(|(name, file)| (file.mod_id, (name.clone(), true)));
        let mut present: HashMap<u32, (String, bool)> = new.collect();
        add_known(&mut present, jars, &self.known);
        let mut asked_all = jars.iter().all(|jar| self.known.contains_key(&jar.sha1));
        let mut seen = HashSet::new();
        while !level.is_empty() {
            let mut wanted: Vec<(String, Vec<&'static str>, u32)> = Vec::new();
            for (name, file) in &level {
                let required = file.dependencies.iter().filter(|d| d.is_required());
                for dependency in required {
                    if seen.insert(dependency.mod_id) {
                        wanted.push((name.clone(), file.loaders(), dependency.mod_id));
                    }
                }
            }
            level = Vec::new();
            let missing = |present: &HashMap<_, _>| {
                let mut wanted = wanted.iter();
                wanted.any(|(_, _, id)| !present.contains_key(id))
            };
            if missing(&present) && !asked_all {
                // It may be there from Modrinth
                let rest = jars.iter().filter(|j| !self.known.contains_key(&j.sha1));
                let rest = self.asker.identify(&self.dir, rest).await?;
                add_known(&mut present, jars, &rest);
                asked_all = true;
            }
            let ids = wanted.iter().map(|(_, _, id)| *id);
            let ids: Vec<u32> = ids.filter(|id| !present.contains_key(id)).collect();
            let projects = self.asker.client.projects(&ids).await?;
            let newest = self.asker.client.newest_files(&projects, &self.filters);
            let newest = newest.await?;
            for (file, loaders, id) in wanted {
                if let Some((name, enabled)) = present.get(&id) {
                    if !enabled {
                        problems.push(Problem::DisabledDependency {
                            file,
                            dependency: name.clone(),
                        });
                    }
                    continue;
                }
                let project = projects.iter().find(|project| project.id == id);
                let is_mod = |p: &&Project| p.class() == Some(ProjectClass::Mod);
                let choice = match (project.filter(is_mod), newest.get(&id)) {
                    (Some(project), Some(new)) => Some((self.choose(project, new)?, new)),
                    _ => None,
                };
                if let Some((Choice::Take(name, download), _)) = &choice
                    && !taken.insert(key(name))
                {
                    // It may be the same file, which a mod of Modrinth brings
                    let sha1 = |m: &Final| m.version.primary_file()?.hashes.sha1.clone();
                    let is_it = |m: &Final| {
                        m.file == *name
                            && sha1(m).is_some_and(|s| s.eq_ignore_ascii_case(&download.sha1))
                    };
                    if !mods.iter().any(is_it) {
                        problems.push(missing_dependency(file, id, project));
                    }
                    continue;
                }
                match choice {
                    Some((Choice::Take(name, download), new)) => {
                        needed.added.push(NewMod {
                            file: name.clone(),
                            project_id: id.to_string(),
                            version: name_of(new),
                            needed_by: file,
                            source: ModSource::CurseForge,
                            download,
                        });
                        mods.push(Final {
                            file: name.clone(),
                            enabled: true,
                            changed: true,
                            version: version_of(id, new),
                        });
                        level.push((name, new.clone()));
                    }
                    Some((Choice::Browser(blocked), _)) => {
                        self.blocked.push(blocked);
                        problems.push(missing_dependency(file, id, project));
                    }
                    _ => match project.and_then(|p| self.other_loader(&file, &loaders, p)) {
                        Some(other) => needed.other_loaders.push(other),
                        None => problems.push(missing_dependency(file, id, project)),
                    },
                }
            }
        }
        Ok(needed)
    }

    /// `file` names a project that it needs only on another loader.
    fn other_loader(
        &self,
        file: &str,
        file_loaders: &[&str],
        project: &Project,
    ) -> Option<OtherLoaderDependency> {
        let has = |number: u32| {
            let mut indexes = project.latest_files_indexes.iter();
            indexes.any(|index| index.mod_loader == Some(number))
        };
        let loaders = LOADERS.iter().filter(|(_, number)| has(*number));
        let loaders: Vec<String> = loaders.map(|(name, _)| name.to_string()).collect();
        let other = loaders.iter().any(|l| file_loaders.contains(&l.as_str()))
            && !loaders.iter().any(|l| self.target.loaders.contains(l));
        other.then(|| OtherLoaderDependency {
            file: file.to_string(),
            project_id: project.id.to_string(),
            title: project.name.clone(),
            loaders,
        })
    }
}

/// By project. Enabled ones are the first of `jars`.
fn add_known(
    present: &mut HashMap<u32, (String, bool)>,
    jars: &[Jar],
    known: &HashMap<String, FingerprintMatch>,
) {
    for jar in jars {
        if let Some(found) = known.get(&jar.sha1) {
            let place = present.entry(found.id);
            place.or_insert_with(|| (jar.name.clone(), jar.enabled));
        }
    }
}

fn missing_dependency(file: String, id: u32, project: Option<&Project>) -> Problem {
    Problem::MissingDependency {
        file,
        project_id: id.to_string(),
        title: project.map(|p| p.name.clone()).unwrap_or_default(),
    }
}

impl Instances {
    /// Plans adding mods of CurseForge, each by its project and the file if one is
    /// chosen, with the required dependencies that are not installed yet. Changes nothing;
    /// apply with [`Instances::apply_upgrade`].
    ///
    /// Files that only a browser may download are taken from the folder `downloads`, or
    /// named in `blocked`. An installed mod is replaced only by a chosen file.
    pub async fn plan_curseforge_install(
        &self,
        client: &CurseForge,
        name: &str,
        wanted: &[(u32, Option<u32>)],
        channel: ReleaseType,
        downloads: Option<&Path>,
    ) -> Result<UpgradePlan, UpgradeError> {
        let least = match channel {
            ReleaseType::Release => VersionType::Release,
            ReleaseType::Beta => VersionType::Beta,
            ReleaseType::Alpha => VersionType::Alpha,
        };
        let site = self.site(name, UpgradeKind::Mods, least)?;
        let (jars, _) = jars(&site.dir, UpgradeKind::Mods)?;
        let asker = Asker::new(client, downloads);
        let mut current = HashMap::new();
        let mut asked = asker.ask(&site.dir, &site.target, &jars, &current).await?;
        asked.add_versions(&mut current);

        let mut plan = UpgradePlan::new(site.name, None, &site.target);
        plan.asked_curseforge = true;
        plan.curseforge = Some(client.clone());
        let ids: Vec<u32> = wanted.iter().map(|(id, _)| *id).collect();
        let projects = client.projects(&ids).await?;
        let newest = client.newest_files(&projects, &asked.filters).await?;
        let chosen: Vec<u32> = wanted.iter().filter_map(|(_, file)| *file).collect();
        let files = client.files(&chosen).await?;
        let mut any_channel = asked.filters.clone();
        any_channel.channel = ReleaseType::Alpha;
        let (mut upgrades, mut new) = (Vec::new(), Vec::new());
        for (id, chosen) in wanted {
            let project = projects.iter().find(|project| project.id == *id);
            let project = project.ok_or_else(|| CurseForgeError::NotFound(id.to_string()))?;
            if project.class() != Some(ProjectClass::Mod) {
                let kind = project.class().map_or("project", ProjectClass::as_str);
                let text = format!("{} is a {kind}, not a mod", project.name);
                return Err(CurseForgeError::UnsupportedContentType(text).into());
            }
            let installed = jars
                .iter()
                .find(|jar| asked.known.get(&jar.sha1).is_some_and(|k| k.id == *id));
            let same = installed
                .filter(|jar| chosen.is_none_or(|chosen| asked.known[&jar.sha1].file.id == chosen));
            if let Some(jar) = same {
                plan.skipped.push(SkippedMod {
                    file: jar.name.clone(),
                    reason: "already installed".into(),
                });
                continue;
            }
            let file = match chosen {
                Some(file) => {
                    let found = files.iter().find(|f| f.id == *file && f.mod_id == *id);
                    let found = found.ok_or_else(|| {
                        CurseForgeError::NotFound(format!("mods/{id}/files/{file}"))
                    })?;
                    Some(found.clone()).filter(|f| any_channel.fits(f))
                }
                None => newest.get(id).cloned(),
            };
            let none = format!("{} for {}", project.name, asked.filters.wanted());
            let none = CurseForgeError::NoCompatibleFile(none);
            let Some(file) = file else {
                return Err(none.into());
            };
            // What an unfinished version needs may be unfinished as well
            asked.filters.channel = asked.filters.channel.max(file.channel());
            match asked.choose(project, &file)? {
                Choice::Take(name, download) => match installed {
                    Some(jar) => upgrades.push(asked.upgrade(jar, *id, &file, name, download)),
                    None => new.push((*id, file, name, download)),
                },
                Choice::Browser(blocked) => asked.blocked.push(blocked),
                Choice::Unusable => return Err(none.into()),
            }
        }
        let mut taken = drop_collisions(&asked.dir, &mut upgrades, &mut plan.skipped)?;
        let mut mods = finals(&jars, &current, &upgrades);
        plan.upgrades = upgrades.into_iter().map(|(u, _)| u).collect();
        for (id, file, name, download) in new {
            if !taken.insert(key(&name)) {
                plan.skipped.push(SkippedMod {
                    file: name,
                    reason: "a file of this name already exists".into(),
                });
                continue;
            }
            mods.push(Final {
                file: name.clone(),
                enabled: true,
                changed: true,
                version: version_of(id, &file),
            });
            plan.added.push(NewMod {
                file: name.clone(),
                project_id: id.to_string(),
                version: name_of(&file),
                needed_by: String::new(),
                source: ModSource::CurseForge,
                download,
            });
            asked.changed.push((name, file));
        }
        let needed = asked
            .dependencies(&jars, &mut mods, &mut taken, &mut plan.problems)
            .await?;
        plan.added.extend(needed.added);
        plan.other_loaders = needed.other_loaders;
        plan.problems
            .extend(incompatibilities(&asked.target, &mods));
        plan.blocked = asked.blocked;
        Ok(plan)
    }
}
