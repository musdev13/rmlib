//! Working out what an upgrade would do, without touching the instance.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

#[cfg(feature = "curseforge")]
use super::curseforge::Asker;
use super::dto::{
    Download, ModSource, ModUpgrade, NewMod, OtherLoaderDependency, Problem, SkippedMod,
    UpgradeKind, UpgradeOptions, UpgradePlan,
};
use super::error::UpgradeError;
use crate::extra::instances::{Instance, InstanceError, Instances};
use crate::extra::modrinth::dto::{Project, VersionDependency};
use crate::extra::modrinth::error::known;
use crate::extra::modrinth::loaders::{FABRIC_API, QUILT};
use crate::extra::modrinth::project::projects_by_id;
use crate::extra::modrinth::version::{
    get_project_versions, get_version, get_versions, versions_from_hashes,
};
use crate::extra::modrinth::{
    ModrinthError, Version, VersionFilters, VersionType, compatible_loaders, hash,
    latest_versions_from_hashes, prefer_loader, replaces,
};

pub(super) const DISABLED: &str = ".disabled";
const BATCH: usize = 500;

/// A jar in `mods`, or a zipped pack.
pub(super) struct Jar {
    pub name: String,
    pub enabled: bool,
    pub sha1: String,
}

/// What the game has to fit.
#[derive(Clone)]
pub(crate) struct Target {
    pub(super) kind: UpgradeKind,
    pub(super) game_version: String,
    /// One of these is enough.
    pub(super) loaders: Vec<String>,
    /// The loader of the instance, for mods. Its builds are preferred.
    loader: Option<&'static str>,
    pub(super) channels: &'static [VersionType],
    /// Projects that servers do not support are refused.
    server_only: bool,
}

/// What is planned for: the folder, the name the plan carries and what fits there.
#[derive(Clone)]
pub(crate) struct Site {
    pub(super) name: String,
    pub(super) dir: PathBuf,
    pub(super) target: Target,
    /// The directory of the server; `None` for an instance.
    server: Option<PathBuf>,
    #[cfg(feature = "curseforge")]
    curseforge: Option<Asker>,
}

#[cfg(feature = "server")]
impl Site {
    /// `loaders` in the order of preference.
    pub(crate) fn server(
        name: String,
        server: PathBuf,
        kind: UpgradeKind,
        game_version: String,
        loaders: &'static [&'static str],
        channel: VersionType,
    ) -> Result<Self, UpgradeError> {
        Ok(Self {
            dir: folder(&server, kind)?,
            name,
            server: Some(server),
            target: Target {
                kind,
                game_version,
                loaders: loaders.iter().map(|l| l.to_string()).collect(),
                loader: loaders.first().copied(),
                channels: channels(channel),
                server_only: true,
            },
            #[cfg(feature = "curseforge")]
            curseforge: None,
        })
    }
}

fn channels(channel: VersionType) -> &'static [VersionType] {
    match channel {
        VersionType::Release => &[VersionType::Release],
        VersionType::Beta => &[VersionType::Release, VersionType::Beta],
        VersionType::Alpha => &[VersionType::Release, VersionType::Beta, VersionType::Alpha],
    }
}

/// What an unfinished version needs may be unfinished as well.
pub(crate) fn channel_of(version: &Version) -> VersionType {
    match version.version_type.as_str() {
        "alpha" => VersionType::Alpha,
        "beta" => VersionType::Beta,
        _ => VersionType::Release,
    }
}

/// Those of the projects that have nothing for a server, with their titles.
async fn client_only(
    project_ids: impl IntoIterator<Item = String>,
) -> Result<HashMap<String, String>, ModrinthError> {
    let mut projects = projects_by_id(project_ids).await?;
    projects.retain(|_, project| project.server_side == "unsupported");
    Ok(projects.into_iter().map(|(id, p)| (id, p.title)).collect())
}

impl Target {
    fn allows(&self, version: &Version) -> bool {
        self.channels
            .iter()
            .any(|c| c.as_str() == version.version_type)
    }

    fn compatible(&self, version: &Version) -> bool {
        version.supports_game_version(&self.game_version)
            && self.loaders.iter().any(|l| version.supports_loader(l))
    }

    fn takes(&self, version: &Version) -> bool {
        self.compatible(version) && self.allows(version)
    }

    /// What a newer version of `old` has to fit. Shaders have loaders of their
    /// own, such as Iris, which the instance does not tell.
    fn replacing(&self, old: &Version) -> Target {
        let mut target = self.clone();
        if self.kind == UpgradeKind::Shaders {
            target.loaders.clone_from(&old.loaders);
        }
        target
    }

    /// The newest version of a project that fits.
    async fn newest(&self, project_id: &str) -> Result<Option<Version>, ModrinthError> {
        let filters = VersionFilters {
            game_versions: Some(vec![self.game_version.clone()]),
            loaders: Some(self.loaders.clone()),
            version_type: None,
        };
        let mut versions = get_project_versions(project_id, &filters).await?;
        versions.retain(|v| v.project_id == project_id && self.compatible(v) && self.allows(v));
        let newest = versions
            .iter()
            .max_by(|a, b| a.date_published.cmp(&b.date_published));
        Ok(newest.map(|newest| self.preferred(&versions, newest).clone()))
    }

    /// The build of the release `chosen` for the loader of the instance, if there is one.
    fn preferred<'a>(
        &self,
        versions: impl IntoIterator<Item = &'a Version>,
        chosen: &'a Version,
    ) -> &'a Version {
        let Some(loader) = self.loader else {
            return chosen;
        };
        if !self.server_only {
            return prefer_loader(versions, chosen, loader);
        }
        let versions: Vec<&Version> = versions.into_iter().collect();
        self.loaders
            .iter()
            .map(|l| (l, prefer_loader(versions.iter().copied(), chosen, l)))
            .find(|(l, v)| v.supports_loader(l))
            .map_or(chosen, |(_, v)| v)
    }

    /// Whether another project may do for this one.
    fn replaceable(&self, project: &str) -> bool {
        self.loader == Some(QUILT) && project == FABRIC_API
    }

    /// Whether an installed project does for a wanted one.
    fn replaces(&self, installed: &str, wanted: &str) -> bool {
        replaces(self.loader, installed, wanted)
    }
}

pub(super) fn is_kind(name: &str, kind: UpgradeKind) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        // Shader loaders ignore case
        .is_some_and(|e| match kind {
            UpgradeKind::Shaders => e.eq_ignore_ascii_case(kind.extension()),
            _ => e == kind.extension(),
        })
}

/// The primary file of a version, if it can be downloaded and verified.
fn download_of(version: &Version, kind: UpgradeKind) -> Option<(String, Download)> {
    let file = version.primary_file()?;
    let sha1 = file.hashes.sha1.as_ref()?.to_ascii_lowercase();
    let sha512 = Some(file.hashes.sha512.clone()?);
    let name = &file.filename;
    (crate::core::safe_name(name)
        && !name.starts_with('.')
        && is_kind(name, kind)
        && !file.url.is_empty())
    .then(|| {
        (
            name.clone(),
            Download {
                url: file.url.clone(),
                sha1,
                sha512,
                size: file.size,
                here: None,
            },
        )
    })
}

pub(super) fn folder(instance: &Path, kind: UpgradeKind) -> Result<PathBuf, UpgradeError> {
    let dir = instance.join(kind.directory());
    if dir.is_symlink() {
        return Err(UpgradeError::LinkedModsDir(dir));
    }
    Ok(dir)
}

/// The files of a folder, enabled ones first; links and unpacked packs are
/// reported apart.
pub(super) fn jars(
    dir: &Path,
    kind: UpgradeKind,
) -> Result<(Vec<Jar>, Vec<SkippedMod>), UpgradeError> {
    let (mut jars, mut skipped) = (Vec::new(), Vec::new());
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((jars, skipped)),
        Err(e) => return Err(UpgradeError::io(dir)(e)),
    };
    for entry in entries {
        let entry = entry.map_err(UpgradeError::io(dir))?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let base = name.strip_suffix(DISABLED);
        let file_type = entry.file_type().map_err(UpgradeError::io(&entry.path()))?;
        if file_type.is_dir() && !kind.is_code() && !name.starts_with('.') {
            skipped.push(SkippedMod {
                file: name,
                reason: "an unpacked folder".into(),
            });
            continue;
        }
        if !is_kind(base.unwrap_or(&name), kind) {
            continue;
        }
        if file_type.is_symlink() {
            skipped.push(SkippedMod {
                file: name,
                reason: "a symbolic link".into(),
            });
        } else if file_type.is_file() {
            let enabled = base.is_none();
            let sha1 = hash::sha1_file(&entry.path())?;
            jars.push(Jar {
                name,
                enabled,
                sha1,
            });
        }
    }
    jars.sort_by(|a, b| (!a.enabled, &a.name).cmp(&(!b.enabled, &b.name)));
    skipped.sort_by(|a, b| a.file.cmp(&b.file));
    Ok((jars, skipped))
}

/// Which files were asked for.
fn selection(
    files: &[String],
    jars: &[Jar],
    kind: UpgradeKind,
) -> Result<HashSet<String>, UpgradeError> {
    if files.is_empty() {
        return Ok(jars.iter().map(|jar| jar.name.clone()).collect());
    }
    let mut selected = HashSet::new();
    for wanted in files {
        let name = Path::new(wanted)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(wanted);
        let exact = jars.iter().find(|jar| jar.name == name);
        let found = exact.or_else(|| {
            jars.iter()
                .find(|jar| jar.name.strip_suffix(DISABLED) == Some(name))
        });
        let found = found.ok_or_else(|| match kind {
            UpgradeKind::Mods | UpgradeKind::Plugins => UpgradeError::NoSuchMod(wanted.clone()),
            _ => UpgradeError::NoSuchPack(wanted.clone()),
        })?;
        selected.insert(found.name.clone());
    }
    Ok(selected)
}

/// Lowercased, since some file systems ignore case.
pub(super) fn key(name: &str) -> String {
    name.to_lowercase()
}

/// Drops upgrades whose new name belongs to a file that stays.
pub(super) fn drop_collisions(
    dir: &Path,
    upgrades: &mut Vec<(ModUpgrade, Version)>,
    skipped: &mut Vec<SkippedMod>,
) -> Result<HashSet<String>, UpgradeError> {
    let existing: Vec<String> = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect::<Result<_, _>>()
            .map_err(UpgradeError::io(dir))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(UpgradeError::io(dir)(e)),
    };
    loop {
        let removed: HashSet<&str> = upgrades.iter().map(|(u, _)| u.file.as_str()).collect();
        let mut taken: HashSet<String> = existing
            .iter()
            .filter(|name| !removed.contains(name.as_str()))
            .map(|name| key(name))
            .collect();
        let collision = upgrades
            .iter()
            .position(|(u, _)| !taken.insert(key(&u.new_file)));
        let Some(index) = collision else {
            return Ok(taken);
        };
        let (upgrade, _) = upgrades.remove(index);
        skipped.push(SkippedMod {
            file: upgrade.file,
            reason: format!("a file named {} already exists", upgrade.new_file),
        });
    }
}

/// A mod as it will be after the upgrade.
pub(super) struct Final {
    pub file: String,
    pub enabled: bool,
    pub changed: bool,
    pub version: Version,
}

/// The known mods as they are after the upgrades.
pub(super) fn finals(
    jars: &[Jar],
    current: &HashMap<String, Version>,
    upgrades: &[(ModUpgrade, Version)],
) -> Vec<Final> {
    let after = |jar: &Jar| {
        let upgrade = upgrades.iter().find(|(u, _)| u.file == jar.name);
        let (file, version) = match upgrade {
            Some((u, new)) => (u.new_file.clone(), new.clone()),
            None => (jar.name.clone(), current.get(&jar.sha1)?.clone()),
        };
        Some(Final {
            file,
            enabled: jar.enabled,
            changed: upgrade.is_some(),
            version,
        })
    };
    jars.iter().filter_map(after).collect()
}

pub(super) fn incompatibilities(target: &Target, mods: &[Final]) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut seen = HashSet::new();
    for (i, a) in mods.iter().enumerate().filter(|(_, m)| m.enabled) {
        for dependency in &a.version.dependencies {
            if dependency.dependency_type != "incompatible" {
                continue;
            }
            for (j, b) in mods.iter().enumerate().filter(|(_, m)| m.enabled) {
                let matches = match (&dependency.version_id, &dependency.project_id) {
                    (Some(version), _) => *version == b.version.id,
                    (None, project) => project.as_deref() == Some(b.version.project_id.as_str()),
                };
                if i != j
                    && matches
                    && (a.changed || b.changed)
                    && seen.insert((i.min(j), i.max(j)))
                {
                    problems.push(Problem::Incompatible {
                        file: a.file.clone(),
                        other: b.file.clone(),
                    });
                }
            }
        }
        // It contains the other one
        for (j, b) in mods.iter().enumerate().filter(|(_, m)| m.enabled) {
            let (project, other) = (&a.version.project_id, &b.version.project_id);
            if project != other
                && target.replaces(project, other)
                && (a.changed || b.changed)
                && seen.insert((i.min(j), i.max(j)))
            {
                problems.push(Problem::Incompatible {
                    file: a.file.clone(),
                    other: b.file.clone(),
                });
            }
        }
    }
    problems
}

/// What Modrinth told about dependencies. Asked about one, it is asked about all that
/// wait as well.
#[derive(Default)]
struct Answers {
    projects: HashMap<String, Option<Project>>,
    versions: HashMap<String, Option<Version>>,
}

impl Answers {
    async fn project<'a>(
        &mut self,
        id: &str,
        waiting: impl Iterator<Item = &'a VersionDependency>,
    ) -> Result<Option<&Project>, ModrinthError> {
        if !self.projects.contains_key(id) {
            let ids = waiting.filter_map(|d| d.project_id.clone());
            let mut ids: HashSet<String> = ids.collect();
            ids.retain(|id| !self.projects.contains_key(id));
            ids.insert(id.to_string());
            let mut found = projects_by_id(ids.iter().cloned()).await?;
            let answers = ids.into_iter().map(|id| (found.remove(&id), id));
            self.projects.extend(answers.map(|(found, id)| (id, found)));
        }
        Ok(self.projects[id].as_ref())
    }

    async fn version<'a>(
        &mut self,
        id: &str,
        waiting: impl Iterator<Item = &'a VersionDependency>,
    ) -> Result<Option<&Version>, ModrinthError> {
        if !self.versions.contains_key(id) {
            let ids = waiting.filter_map(|d| d.version_id.clone());
            let mut ids: HashSet<String> = ids.collect();
            ids.retain(|id| !self.versions.contains_key(id));
            ids.insert(id.to_string());
            let ids: Vec<String> = ids.into_iter().collect();
            let found = get_versions(&ids).await?;
            self.versions.extend(ids.into_iter().map(|id| (id, None)));
            let found = found.into_iter().map(|v| (v.id.clone(), Some(v)));
            self.versions.extend(found);
        }
        Ok(self.versions[id].as_ref())
    }
}

/// Why a required project has no version that fits: `file` needs it only on another
/// loader, or it is missing.
fn unmet(
    target: &Target,
    file: &str,
    file_loaders: &[String],
    project_id: String,
    project: Option<&Project>,
) -> Result<OtherLoaderDependency, Problem> {
    let (title, loaders) = project
        .map(|project| (project.title.clone(), project.loaders.clone()))
        .unwrap_or_default();
    let file = file.to_string();
    let other = loaders.iter().any(|l| file_loaders.contains(l))
        && !loaders.iter().any(|l| target.loaders.contains(l));
    if other {
        Ok(OtherLoaderDependency {
            file,
            project_id,
            title,
            loaders,
        })
    } else {
        Err(Problem::MissingDependency {
            file,
            project_id,
            title,
        })
    }
}

/// Follows the required dependencies of the changed mods, adding what is missing.
async fn add_dependencies(
    target: &Target,
    mods: &mut Vec<Final>,
    taken: &mut HashSet<String>,
    other_loaders: &mut Vec<OtherLoaderDependency>,
    problems: &mut Vec<Problem>,
) -> Result<Vec<NewMod>, UpgradeError> {
    let mut added = Vec::new();
    let required = |m: &Final| -> Vec<(String, VersionDependency)> {
        let dependencies = m.version.dependencies.iter().filter(|d| d.is_required());
        dependencies.map(|d| (m.file.clone(), d.clone())).collect()
    };
    let changed = mods.iter().filter(|m| m.changed && m.enabled);
    let mut queue: VecDeque<_> = changed.flat_map(required).collect();
    // What another mod may replace, which a later dependency may bring
    let mut last = VecDeque::new();
    let mut failed = HashSet::new();
    let mut answers = Answers::default();
    loop {
        let (item, postponed) = match queue.pop_front() {
            Some(item) => (item, false),
            None => match last.pop_front() {
                Some(item) => (item, true),
                None => break,
            },
        };
        let (file, mut dependency) = item;
        // Of those that wait, what is installed already is not asked about
        let is_there = |id: &String| {
            let mut mods = mods.iter();
            mods.any(|m| target.replaces(&m.version.project_id, id))
        };
        let waiting = || {
            let waiting = queue.iter().chain(&last).map(|(_, d)| d);
            waiting.filter(|d| !d.project_id.as_ref().is_some_and(is_there))
        };
        let mut project = dependency.project_id.clone();
        let pinned = dependency.version_id.as_deref();
        // A dependency may name only a version
        let mut found = None;
        if let (None, Some(id)) = (&project, pinned) {
            let version = answers.version(id, waiting()).await?;
            found = version.filter(|v| target.takes(v)).cloned();
            project = found.as_ref().map(|v| v.project_id.clone());
        }
        let Some(project) = project else {
            if let Some(version) = pinned {
                problems.push(Problem::MissingDependency {
                    file: file.clone(),
                    project_id: format!("of version {version}"),
                    title: String::new(),
                });
            }
            continue;
        };
        if !postponed && target.replaceable(&project) {
            dependency.project_id = Some(project);
            last.push_back((file, dependency));
            continue;
        }
        let installed = mods
            .iter()
            .filter(|m| target.replaces(&m.version.project_id, &project))
            .max_by_key(|m| m.enabled);
        if let Some(present) = installed {
            if !present.enabled {
                problems.push(Problem::DisabledDependency {
                    file: file.clone(),
                    dependency: present.file.clone(),
                });
            }
            continue;
        }
        if target.server_only
            && !failed.contains(&project)
            && let Some(known) = answers.project(&project, waiting()).await?
            && known.server_side == "unsupported"
        {
            let title = known.title.clone();
            failed.insert(project.clone());
            problems.push(Problem::ClientOnlyDependency {
                file,
                project_id: project,
                title,
            });
            continue;
        }
        if target.server_only && failed.contains(&project) {
            continue;
        }
        if found.is_none() {
            found = match pinned {
                Some(id) => {
                    let version = answers.version(id, waiting()).await?;
                    version.filter(|v| target.takes(v)).cloned()
                }
                None => known(target.newest(&project).await)?.flatten(),
            };
        }
        let download = found.as_ref().and_then(|v| download_of(v, target.kind));
        match (found, download) {
            (Some(version), Some((name, download))) if taken.insert(key(&name)) => {
                added.push(NewMod {
                    file: name.clone(),
                    project_id: project,
                    version: version.version_number.clone(),
                    needed_by: file.clone(),
                    source: ModSource::Modrinth,
                    download,
                });
                let new = Final {
                    file: name,
                    enabled: true,
                    changed: true,
                    version,
                };
                queue.extend(required(&new));
                mods.push(new);
            }
            _ => {
                if failed.contains(&project) {
                    continue;
                }
                let of = mods.iter().find(|m| m.file == file);
                let loaders = of.map_or(&[][..], |m| &m.version.loaders);
                let known = answers.project(&project, waiting()).await?;
                match unmet(target, &file, loaders, project.clone(), known) {
                    Ok(other) => {
                        if !other_loaders.iter().any(|o| o.project_id == project) {
                            other_loaders.push(other);
                        }
                    }
                    Err(problem) => {
                        failed.insert(project);
                        problems.push(problem);
                    }
                }
            }
        }
    }
    Ok(added)
}

impl Instances {
    /// The instance and what its files have to fit.
    fn target(
        &self,
        name: &str,
        kind: UpgradeKind,
        channel: VersionType,
    ) -> Result<(Instance, Target), UpgradeError> {
        if kind == UpgradeKind::Plugins {
            return Err(UpgradeError::Unsupported(kind));
        }
        // The mod lock file would be left behind
        #[cfg(not(feature = "resman-mods"))]
        if kind == UpgradeKind::Mods {
            return Err(UpgradeError::Unsupported(kind));
        }
        let instance = self.get(name)?;
        if self.snapshots(name)?.pending() {
            return Err(InstanceError::Interrupted(instance.name).into());
        }
        let loaders = match (kind, instance.loader()) {
            (UpgradeKind::ResourcePacks, _) => vec!["minecraft".to_string()],
            // Known once the installed ones are
            (UpgradeKind::Shaders, _) => Vec::new(),
            (_, Some((loader, _))) => compatible_loaders(loader.id()),
            (_, None) => return Err(UpgradeError::NoLoader(instance.name.clone())),
        };
        let game_version = instance.config.version_id.clone().ok_or_else(|| {
            let name = instance.name.clone();
            match kind {
                UpgradeKind::Mods => UpgradeError::NoLoader(name),
                _ => UpgradeError::NoVersion(name),
            }
        })?;
        let target = Target {
            kind,
            game_version,
            loaders,
            loader: instance
                .loader()
                .map(|(loader, _)| loader.id())
                .filter(|_| kind == UpgradeKind::Mods),
            channels: channels(channel),
            server_only: false,
        };
        Ok((instance, target))
    }

    /// Looks up the mods, resource packs or shaders of an instance on Modrinth and
    /// works out their upgrades for its Minecraft version. Mods also have to fit
    /// its loader, shaders a loader of the installed version. Nothing is changed.
    pub async fn plan_upgrade(
        &self,
        name: &str,
        options: &UpgradeOptions,
    ) -> Result<UpgradePlan, UpgradeError> {
        #[cfg_attr(not(feature = "curseforge"), allow(unused_mut))]
        let mut site = self.site(name, options.kind, options.channel)?;
        #[cfg(feature = "curseforge")]
        if let Some(client) = &options.curseforge {
            site.curseforge = Some(Asker::new(client, options.downloads.as_deref()));
        }
        upgrade_plan(site, &options.files).await
    }

    /// [`plan_upgrade`](Self::plan_upgrade) for every instance, at most
    /// `concurrency` at once, in the order of [`names`](Self::names). One that
    /// cannot be checked, such as one without a loader, gives its error and does
    /// not stop the others.
    pub async fn plan_upgrades(
        &self,
        options: &UpgradeOptions,
        concurrency: usize,
    ) -> Result<Vec<(String, Result<UpgradePlan, UpgradeError>)>, InstanceError> {
        let mut waiting = self.names()?.into_iter().enumerate();
        let mut running = tokio::task::JoinSet::new();
        let mut done = Vec::new();
        loop {
            while running.len() < concurrency.max(1)
                && let Some((index, name)) = waiting.next()
            {
                let (instances, options) = (self.clone(), options.clone());
                running.spawn(async move {
                    let plan = instances.plan_upgrade(&name, &options).await;
                    (index, name, plan)
                });
            }
            match running.join_next().await {
                Some(Ok(finished)) => done.push(finished),
                // Nothing cancels the tasks
                Some(Err(e)) => std::panic::resume_unwind(e.into_panic()),
                None => break,
            }
        }
        done.sort_by_key(|(index, ..)| *index);
        Ok(done
            .into_iter()
            .map(|(_, name, plan)| (name, plan))
            .collect())
    }

    pub(super) fn site(
        &self,
        name: &str,
        kind: UpgradeKind,
        channel: VersionType,
    ) -> Result<Site, UpgradeError> {
        let (instance, target) = self.target(name, kind, channel)?;
        Ok(Site {
            dir: folder(&instance.dir, kind)?,
            name: instance.name,
            target,
            server: None,
            #[cfg(feature = "curseforge")]
            curseforge: None,
        })
    }
}

pub(crate) async fn upgrade_plan(
    site: Site,
    files: &[String],
) -> Result<UpgradePlan, UpgradeError> {
    #[cfg(feature = "curseforge")]
    if site.curseforge.is_some() {
        let mut without = site.clone();
        without.curseforge = None;
        return match plan_of(site, files).await {
            // It is an addition: Modrinth has to work without it
            Err(UpgradeError::CurseForge(e)) => {
                let mut plan = plan_of(without, files).await?;
                plan.curseforge_error = Some(e.to_string());
                Ok(plan)
            }
            plan => plan,
        };
    }
    plan_of(site, files).await
}

async fn plan_of(site: Site, files: &[String]) -> Result<UpgradePlan, UpgradeError> {
    let Site {
        name,
        dir,
        mut target,
        server,
        #[cfg(feature = "curseforge")]
        curseforge,
    } = site;
    let kind = target.kind;
    let (jars, mut skipped) = jars(&dir, kind)?;
    let selected = selection(files, &jars, kind)?;

    let hashes: Vec<&str> = jars
        .iter()
        .map(|jar| jar.sha1.as_str())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut current: HashMap<String, Version> = HashMap::new();
    let mut latest: HashMap<String, Version> = HashMap::new();
    for batch in hashes.chunks(BATCH) {
        current.extend(versions_from_hashes(batch).await?);
    }
    if kind == UpgradeKind::Shaders {
        let loaders: BTreeSet<&String> = current.values().flat_map(|v| &v.loaders).collect();
        target.loaders = loaders.into_iter().cloned().collect();
    }
    let loaders: Vec<&str> = target.loaders.iter().map(String::as_str).collect();
    // Without a loader no version is known
    for batch in hashes.chunks(BATCH).filter(|_| !loaders.is_empty()) {
        latest.extend(
            latest_versions_from_hashes(batch, &loaders, &[&target.game_version], target.channels)
                .await?,
        );
    }

    // Of what other loaders run too, the newest may lack a build for this one
    let mut own: HashMap<String, Version> = HashMap::new();
    if let Some(loader) = target.loader.filter(|_| loaders.len() > 1) {
        // A server also takes the next one in its order of preference
        let preferred = match target.server_only {
            true => loaders.clone(),
            false => vec![loader],
        };
        for loader in preferred {
            for batch in hashes.chunks(BATCH) {
                let found = latest_versions_from_hashes(
                    batch,
                    &[loader],
                    &[&target.game_version],
                    target.channels,
                )
                .await?;
                for (hash, version) in found {
                    own.entry(hash).or_insert(version);
                }
            }
        }
    }

    let mut upgrades: Vec<(ModUpgrade, Version)> = Vec::new();
    let mut unknown = Vec::new();
    let mut up_to_date = Vec::new();
    let mut projects = HashSet::new();
    let installed: HashSet<&str> = current.values().map(|v| v.id.as_str()).collect();
    for jar in &jars {
        let Some(old) = current.get(&jar.sha1) else {
            unknown.push(jar.name.clone());
            continue;
        };
        if !selected.contains(&jar.name) {
            continue;
        }
        let mut skip = |reason: String| {
            skipped.push(SkippedMod {
                file: jar.name.clone(),
                reason,
            })
        };
        if !projects.insert(old.project_id.clone()) {
            skip("another file of the same project".into());
            continue;
        }
        // The upgrade is the main file, which may be another variant of the pack
        let main = old.primary_file().and_then(|f| f.hashes.sha1.as_ref());
        if !kind.is_code() && !main.is_some_and(|h| h.eq_ignore_ascii_case(&jar.sha1)) {
            skip("not the main file of its version".into());
            continue;
        }
        let target = target.replacing(old);
        let mut candidate = latest
            .get(&jar.sha1)
            .filter(|v| v.project_id == old.project_id)
            .cloned();
        // The answer is checked, and asked again the long way if it does not fit
        if candidate
            .as_ref()
            .is_some_and(|v| !target.compatible(v) || !target.allows(v))
        {
            candidate = target.newest(&old.project_id).await?;
        }
        let own = own
            .get(&jar.sha1)
            .filter(|v| target.compatible(v) && target.allows(v));
        candidate = candidate.map(|v| target.preferred(own, &v).clone());
        // Never an older version
        let Some(new) =
            candidate.filter(|v| v.id != old.id && v.date_published > old.date_published)
        else {
            if target.compatible(old) {
                up_to_date.push(jar.name.clone());
            } else {
                skip(format!(
                    "no newer version for Minecraft {} with {}",
                    target.game_version,
                    target.loaders.join(", ")
                ));
            }
            continue;
        };
        if installed.contains(new.id.as_str()) {
            skip(format!("{} is already installed", new.version_number));
            continue;
        }
        let Some((mut new_file, download)) = download_of(&new, kind) else {
            skip(format!(
                "{} has no usable {}",
                new.version_number,
                kind.extension()
            ));
            continue;
        };
        if download.sha1 == jar.sha1 {
            up_to_date.push(jar.name.clone());
            continue;
        }
        if !jar.enabled {
            new_file.push_str(DISABLED);
        }
        upgrades.push((
            ModUpgrade {
                file: jar.name.clone(),
                new_file,
                enabled: jar.enabled,
                project_id: old.project_id.clone(),
                from_version: old.version_number.clone(),
                to_version: new.version_number.clone(),
                source: ModSource::Modrinth,
                old_sha1: jar.sha1.clone(),
                download,
            },
            new,
        ));
    }

    #[cfg(feature = "curseforge")]
    let mut asked = match &curseforge {
        Some(asker) => {
            let mut asked = asker.ask(&dir, &target, &jars, &current).await?;
            unknown.retain(|name| !asked.is_known(name));
            let news = asked.upgrades(&jars, &selected).await?;
            upgrades.extend(news.upgrades);
            up_to_date.extend(news.up_to_date);
            skipped.extend(news.skipped);
            asked.add_versions(&mut current);
            Some(asked)
        }
        None => None,
    };

    let mut taken = drop_collisions(&dir, &mut upgrades, &mut skipped)?;
    let (mut added, mut other_loaders, mut problems) = (Vec::new(), Vec::new(), Vec::new());
    // What a pack requires is mostly a mod, which does not belong in its folder
    if kind.is_code() {
        let mut mods = finals(&jars, &current, &upgrades);
        added = add_dependencies(
            &target,
            &mut mods,
            &mut taken,
            &mut other_loaders,
            &mut problems,
        )
        .await?;
        #[cfg(feature = "curseforge")]
        if let Some(asked) = &mut asked {
            let needed = asked
                .dependencies(&jars, &mut mods, &mut taken, &mut problems)
                .await?;
            other_loaders.extend(needed.other_loaders);
            added.extend(needed.added);
        }
        problems.extend(incompatibilities(&target, &mods));
    }

    #[cfg_attr(not(feature = "curseforge"), allow(unused_mut))]
    let mut plan = UpgradePlan {
        upgrades: upgrades.into_iter().map(|(u, _)| u).collect(),
        added,
        unknown,
        up_to_date,
        skipped,
        other_loaders,
        problems,
        ..UpgradePlan::new(name, server, &target)
    };
    #[cfg(feature = "curseforge")]
    if let (Some(asker), Some(asked)) = (curseforge, asked) {
        plan.asked_curseforge = true;
        plan.blocked = asked.blocked;
        plan.curseforge = Some(asker.client);
    }
    Ok(plan)
}

impl Instances {
    /// Plans adding the Modrinth project `project_id` (the ID, not the slug) with
    /// the required dependencies that are not installed yet. Changes nothing;
    /// apply with [`Instances::apply_upgrade`].
    ///
    /// The plan has no upgrades. The requested mod is the first of `added`, with
    /// an empty `needed_by`. A project that is already installed gives an empty
    /// plan whose `skipped` names the file.
    pub async fn plan_mod_install(
        &self,
        name: &str,
        project_id: &str,
        channel: VersionType,
    ) -> Result<UpgradePlan, UpgradeError> {
        let wanted = vec![(project_id.to_string(), None)];
        self.plan_install(name, wanted, channel).await
    }

    /// Like [`Instances::plan_mod_install`] for several projects at once. One
    /// without a fitting version is named in `skipped` by its ID.
    pub async fn plan_mods_install(
        &self,
        name: &str,
        project_ids: &[String],
        channel: VersionType,
    ) -> Result<UpgradePlan, UpgradeError> {
        let wanted = project_ids.iter().map(|id| (id.clone(), None)).collect();
        self.plan_install(name, wanted, channel).await
    }

    /// Like [`Instances::plan_mod_install`], with the version `version_id` instead
    /// of the newest release. It has to fit the instance.
    ///
    /// Another installed version of the project is replaced, also by an older one:
    /// then the mod is the only one of `upgrades`.
    pub async fn plan_mod_version_install(
        &self,
        name: &str,
        project_id: &str,
        version_id: &str,
    ) -> Result<UpgradePlan, UpgradeError> {
        let version = get_version(version_id).await?;
        let channel = channel_of(&version);
        let wanted = vec![(project_id.to_string(), Some(version))];
        self.plan_install(name, wanted, channel).await
    }

    async fn plan_install(
        &self,
        name: &str,
        wanted: Vec<(String, Option<Version>)>,
        channel: VersionType,
    ) -> Result<UpgradePlan, UpgradeError> {
        let site = self.site(name, UpgradeKind::Mods, channel)?;
        install_plan(site, wanted).await
    }
}

impl UpgradePlan {
    pub(super) fn new(instance: String, server: Option<PathBuf>, target: &Target) -> Self {
        Self {
            server,
            kind: target.kind,
            instance,
            game_version: target.game_version.clone(),
            loader: target.loaders.join(", "),
            upgrades: Vec::new(),
            added: Vec::new(),
            unknown: Vec::new(),
            up_to_date: Vec::new(),
            skipped: Vec::new(),
            other_loaders: Vec::new(),
            problems: Vec::new(),
            #[cfg(feature = "curseforge")]
            blocked: Vec::new(),
            asked_curseforge: false,
            curseforge_error: None,
            #[cfg(feature = "curseforge")]
            curseforge: None,
        }
    }
}

/// `wanted` are project IDs, each with the version if one is chosen.
pub(crate) async fn install_plan(
    site: Site,
    wanted: Vec<(String, Option<Version>)>,
) -> Result<UpgradePlan, UpgradeError> {
    let Site {
        name,
        dir,
        target,
        server,
        ..
    } = site;
    let kind = target.kind;
    let (jars, _) = jars(&dir, kind)?;
    let hashes: Vec<&str> = jars
        .iter()
        .map(|jar| jar.sha1.as_str())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut current: HashMap<String, Version> = HashMap::new();
    for batch in hashes.chunks(BATCH) {
        current.extend(versions_from_hashes(batch).await?);
    }

    let mut plan = UpgradePlan::new(name, server, &target);
    let unknown = jars.iter().filter(|jar| !current.contains_key(&jar.sha1));
    plan.unknown = unknown.map(|jar| jar.name.clone()).collect();
    let several = wanted.len() > 1;
    let mut upgrades = Vec::new();
    let mut new = Vec::new();
    let mut of_client = match target.server_only {
        true => client_only(wanted.iter().map(|(id, _)| id.clone())).await?,
        false => HashMap::new(),
    };
    for (project_id, chosen) in wanted {
        if let Some(title) = of_client.remove(&project_id) {
            return Err(UpgradeError::ClientOnly { project_id, title });
        }
        let known = |jar: &Jar| current.get(&jar.sha1);
        let instead = jars.iter().find(|jar| {
            jar.enabled
                && known(jar).is_some_and(|v| {
                    v.project_id != project_id && target.replaces(&v.project_id, &project_id)
                })
        });
        if let Some(jar) = instead {
            plan.skipped.push(SkippedMod {
                file: jar.name.clone(),
                reason: "already installed, and contains the requested mod".into(),
            });
            continue;
        }
        let installed = |jar: &&Jar| known(jar).is_some_and(|v| v.project_id == project_id);
        let same = |jar: &&Jar| match &chosen {
            Some(version) => known(jar).is_some_and(|v| v.id == version.id),
            None => installed(jar),
        };
        if let Some(jar) = jars.iter().find(same) {
            plan.skipped.push(SkippedMod {
                file: jar.name.clone(),
                reason: "already installed".into(),
            });
            continue;
        }
        let version = match chosen {
            Some(version) => {
                Some(version).filter(|v| v.project_id == project_id && target.compatible(v))
            }
            None => target.newest(&project_id).await?,
        };
        let found =
            version.and_then(|v| download_of(&v, target.kind).map(|(file, d)| (v, file, d)));
        let Some((version, file, download)) = found else {
            let reason = format!(
                "no version for Minecraft {} with {}",
                target.game_version,
                target.loaders.join(", ")
            );
            if !several {
                return Err(ModrinthError::NoCompatibleVersion(reason).into());
            }
            plan.skipped.push(SkippedMod {
                file: project_id,
                reason,
            });
            continue;
        };
        let Some(jar) = jars.iter().find(installed) else {
            let add = NewMod {
                file,
                project_id,
                version: version.version_number.clone(),
                needed_by: String::new(),
                source: ModSource::Modrinth,
                download,
            };
            new.push((add, version));
            continue;
        };
        let ending = if jar.enabled { "" } else { DISABLED };
        upgrades.push((
            ModUpgrade {
                file: jar.name.clone(),
                new_file: format!("{file}{ending}"),
                enabled: jar.enabled,
                from_version: current[&jar.sha1].version_number.clone(),
                project_id,
                to_version: version.version_number.clone(),
                source: ModSource::Modrinth,
                old_sha1: jar.sha1.clone(),
                download,
            },
            version,
        ));
    }
    let mut taken = drop_collisions(&dir, &mut upgrades, &mut plan.skipped)?;
    let mut mods = finals(&jars, &current, &upgrades);
    plan.upgrades = upgrades.into_iter().map(|(u, _)| u).collect();
    for (add, version) in new {
        if !taken.insert(key(&add.file)) {
            plan.skipped.push(SkippedMod {
                file: add.file,
                reason: "a file of this name already exists".into(),
            });
            continue;
        }
        mods.push(Final {
            file: add.file.clone(),
            enabled: true,
            changed: true,
            version,
        });
        plan.added.push(add);
    }
    let dependencies = add_dependencies(
        &target,
        &mut mods,
        &mut taken,
        &mut plan.other_loaders,
        &mut plan.problems,
    )
    .await?;
    plan.added.extend(dependencies);
    plan.problems.extend(incompatibilities(&target, &mods));
    Ok(plan)
}
