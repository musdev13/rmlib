//! Comparing the pack of an instance, another version of it and what is on the disk.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

#[cfg(feature = "curseforge")]
use super::curseforge::{fill_repair, fill_update, still_blocked};
use super::dto::{
    Action, KeptFile, KeptReason, PackFileUpdate, PackPlan, PackRepairOptions, PackStep,
    PackUpdateOptions, ReplacedFile, ReplacedReason, Source,
};
use super::error::PackError;
#[cfg(feature = "curseforge")]
use super::record::curseforge_project;
use super::record::{Archive, Item, PackFile, Place, Record, is_curseforge, mod_ids};
#[cfg(feature = "curseforge")]
use crate::extra::curseforge::CurseForge;
use crate::extra::instances::mrpack::pack_settings;
use crate::extra::instances::snapshot::ignores_case;
use crate::extra::instances::{Instance, InstanceError, Instances, Loader, PackInfo};
use crate::extra::modrinth::hash::sha1_file;
use crate::extra::modrinth::skip_files;
use crate::extra::modrinth::version::versions_from_hashes;
use crate::extra::profiles::InstanceConfig;

#[cfg(not(feature = "curseforge"))]
type CurseForge = std::convert::Infallible;

const DISABLED: &str = ".disabled";
pub(super) const LOOKUP_BATCH: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    path: String,
    /// `None` for a link or a directory, which are never replaced.
    sha1: Option<String>,
}

impl Found {
    fn is(&self, item: &Item<'_>) -> bool {
        let sha1 = self.sha1.as_deref();
        sha1.is_some_and(|sha1| sha1.eq_ignore_ascii_case(item.sha1))
    }

    fn is_disabled(&self) -> bool {
        can_be_disabled(&self.path) && self.path.ends_with(DISABLED)
    }

    /// A mod that the player switched on or off, unlike `old`, stays so.
    fn successor(&self, old: Option<&Item<'_>>, path: &str) -> String {
        let as_before = |old: &Item<'_>| old.path.ends_with(DISABLED) == self.is_disabled();
        if !can_be_disabled(path) || old.is_some_and(as_before) {
            return path.to_string();
        }
        let suffix = if self.is_disabled() { DISABLED } else { "" };
        format!("{}{suffix}", enabled(path))
    }
}

fn enabled(path: &str) -> &str {
    path.strip_suffix(DISABLED).unwrap_or(path)
}

fn can_be_disabled(path: &str) -> bool {
    let path = enabled(path).to_ascii_lowercase();
    path.ends_with(".jar") || path.ends_with(".zip")
}

/// The files of the instance; each is hashed once.
struct Files<'a> {
    dir: &'a Path,
    ignores_case: bool,
    sha1: HashMap<String, String>,
}

impl<'a> Files<'a> {
    fn new(dir: &'a Path) -> Self {
        Self {
            dir,
            ignores_case: ignores_case(dir),
            sha1: HashMap::new(),
        }
    }

    /// The same for two names of one file.
    fn key(&self, path: &str) -> String {
        match self.ignores_case {
            true => path.to_lowercase(),
            false => path.to_string(),
        }
    }

    fn sha1(&mut self, path: &str) -> Result<String, PackError> {
        let key = self.key(path);
        if let Some(known) = self.sha1.get(&key) {
            return Ok(known.clone());
        }
        let sha1 = sha1_file(&self.dir.join(path))?;
        self.sha1.insert(key, sha1.clone());
        Ok(sha1)
    }

    /// Whether a folder on the way to it is a symbolic link.
    fn linked(&self, relative: &str) -> bool {
        let mut parent = self.dir.to_path_buf();
        let mut parts: Vec<&str> = relative.split('/').collect();
        parts.pop();
        parts.into_iter().any(|part| {
            parent.push(part);
            parent.is_symlink()
        })
    }

    /// Whether the file of the pack is there, seen through a link. Only reads.
    fn is_there(&mut self, item: &Item<'_>) -> bool {
        let sha1 = self.sha1(item.path);
        sha1.is_ok_and(|sha1| sha1.eq_ignore_ascii_case(item.sha1))
    }

    /// Its name now, disabled or not, and whether it is an ordinary file.
    fn place(&self, relative: &str) -> Option<(String, bool)> {
        let mut paths = vec![relative.to_string()];
        if can_be_disabled(relative) {
            // The pack itself can have a disabled mod, which the player enabled
            paths.push(enabled(relative).to_string());
            paths.push(format!("{}{DISABLED}", enabled(relative)));
        }
        paths.into_iter().find_map(|path| {
            let metadata = self.dir.join(&path).symlink_metadata().ok()?;
            Some((path, metadata.is_file()))
        })
    }

    fn find(&mut self, relative: &str) -> Result<Option<Found>, PackError> {
        let Some((path, is_file)) = self.place(relative) else {
            return Ok(None);
        };
        let sha1 = is_file.then(|| self.sha1(&path)).transpose()?;
        Ok(Some(Found { path, sha1 }))
    }
}

/// By SHA-1.
#[cfg(feature = "curseforge")]
async fn curseforge_projects(
    client: &CurseForge,
    dir: &Path,
    unknown: &BTreeMap<String, Found>,
) -> Result<HashMap<String, String>, PackError> {
    let mut prints = Vec::new();
    for (sha1, found) in unknown {
        let path = dir.join(&found.path);
        let print = crate::extra::curseforge::Print::of(&path, sha1);
        prints.push(print.map_err(PackError::io(&path))?);
    }
    let known = client.identify(&prints).await?.into_iter();
    Ok(known
        .map(|(sha1, found)| (sha1, curseforge_project(found.id)))
        .collect())
}

/// The project of the pack whose mods are in the file at `path` too, by their ids.
fn same_mod(path: &Path, items: &[Item<'_>], loader: Option<Loader>) -> Option<String> {
    let known = |file: &&PackFile| !file.mods.is_empty();
    let mut known = items.iter().filter_map(|i| i.file).filter(known).peekable();
    known.peek()?;
    let ids = mod_ids(path, loader);
    let is_in = |file: &&PackFile| file.mods.iter().all(|id| ids.contains(id));
    known.find(is_in)?.project()
}

/// Mods that are not where the packs have them, by their project. Modrinth or CurseForge is
/// asked only about files that are in none of the packs.
#[cfg_attr(not(feature = "curseforge"), allow(unused_variables))]
async fn own_mods(
    files: &mut Files<'_>,
    items: &[Item<'_>],
    wanted: &HashSet<String>,
    curseforge: Option<&CurseForge>,
    loader: Option<Loader>,
) -> Result<HashMap<String, Vec<Found>>, PackError> {
    let mods = files.dir.join("mods");
    let mut own: HashMap<String, Vec<Found>> = HashMap::new();
    let mut unknown = BTreeMap::new();
    if !wanted.is_empty() && !mods.is_symlink() {
        for entry in std::fs::read_dir(&mods).into_iter().flatten().flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !enabled(&name).ends_with(".jar")
                || !entry.file_type().is_ok_and(|kind| kind.is_file())
            {
                continue;
            }
            let path = format!("mods/{name}");
            let sha1 = Some(files.sha1(&path)?);
            let found = Found { path, sha1 };
            let same: Vec<&Item<'_>> = items.iter().filter(|item| found.is(item)).collect();
            if same.is_empty() {
                unknown.insert(found.sha1.clone().unwrap_or_default(), found);
            } else if !same
                .iter()
                .any(|item| files.key(enabled(item.path)) == files.key(enabled(&found.path)))
                && let Some(project) = same.iter().find_map(|item| item.project())
            {
                // Modrinth and the pack can have different names for a file
                own.entry(project).or_default().push(found);
            }
        }
    }
    let mut projects = HashMap::new();
    if !wanted.iter().all(|project| is_curseforge(project)) {
        let hashes: Vec<&str> = unknown.keys().map(String::as_str).collect();
        for batch in hashes.chunks(LOOKUP_BATCH) {
            let versions = versions_from_hashes(batch).await?.into_iter();
            projects.extend(versions.map(|(sha1, version)| (sha1, version.project_id)));
        }
    }
    #[cfg(feature = "curseforge")]
    if let Some(client) = curseforge
        && !unknown.is_empty()
        && wanted.iter().any(|project| is_curseforge(project))
    {
        projects.extend(curseforge_projects(client, files.dir, &unknown).await?);
    }
    for (sha1, found) in unknown {
        let known = projects.remove(&sha1).filter(|p| wanted.contains(p));
        let known = known.or_else(|| same_mod(&files.dir.join(&found.path), items, loader));
        if let Some(project) = known {
            own.entry(project).or_default().push(found);
        }
    }
    Ok(own)
}

fn source(item: &Item<'_>) -> Result<Source, KeptReason> {
    let sha1 = item.sha1.to_string();
    let Some(file) = item.file else {
        let path = item.path.to_string();
        return Ok(Source::Archive { path, sha1 });
    };
    match (&file.curseforge, &file.place) {
        (None, _) | (_, Place::Address) => Ok(Source::Download(file.file.clone())),
        (_, Place::Here(from)) => Ok(Source::Here {
            from: from.clone(),
            sha1,
        }),
        (_, Place::BrowserOnly) => Err(KeptReason::BrowserOnly),
        (_, Place::NotAsked) => Err(KeptReason::NeedsKey),
        (_, Place::Gone) => Err(KeptReason::Gone),
    }
}

/// A file that was awaited and can be had now.
pub(super) struct Arrived {
    pub path: String,
    /// What the pack had there instead.
    pub before: Option<PackFile>,
}

/// The files of a pack of CurseForge that are missing, or named and changed.
#[cfg(feature = "curseforge")]
fn to_ask_for(
    files: &mut Files<'_>,
    record: &Record,
    named: &[String],
) -> Result<Vec<String>, PackError> {
    let mut wanted = Vec::new();
    for (path, item) in record.items() {
        if files.linked(path) {
            continue;
        }
        let ask = match files.find(path)? {
            None => true,
            Some(found) => named.iter().any(|name| name == path) && !found.is(&item),
        };
        if ask {
            wanted.push(path.to_string());
        }
    }
    Ok(wanted)
}

impl PackPlan {
    fn new(instance: &Instance, seen: Vec<u8>) -> Self {
        let from = instance.pack.clone().unwrap_or_default();
        Self {
            instance: instance.name.clone(),
            to: from.clone(),
            from,
            minecraft: None,
            loader: None,
            added: Vec::new(),
            updated: Vec::new(),
            removed: Vec::new(),
            kept: Vec::new(),
            replaced: Vec::new(),
            download: 0,
            #[cfg(feature = "curseforge")]
            blocked: Vec::new(),
            left_out: Vec::new(),
            repair: false,
            #[cfg(feature = "curseforge")]
            curseforge: None,
            actions: Vec::new(),
            archive: None,
            seen,
            record: None,
            settings: None,
            backup_worlds: false,
        }
    }

    fn client(&self) -> Option<&CurseForge> {
        #[cfg(feature = "curseforge")]
        return self.curseforge.as_ref();
        #[cfg(not(feature = "curseforge"))]
        None
    }

    fn keep(&mut self, path: &str, reason: KeptReason) {
        self.kept.push(KeptFile {
            path: path.to_string(),
            reason,
        });
    }

    /// `old` is what the pack had there before.
    fn put(&mut self, item: &Item<'_>, old: Option<&Item<'_>>, files: &[Found]) {
        let source = match source(item) {
            Ok(source) => source,
            Err(reason) => return self.keep(item.path, reason),
        };
        let path = match files.first() {
            Some(file) => file.successor(old, item.path),
            None => item.path.to_string(),
        };
        match files.first() {
            Some(file) => self.updated.push(PackFileUpdate {
                file: file.path.clone(),
                new_file: path.clone(),
            }),
            None => self.added.push(path.clone()),
        }
        for file in files {
            // By another name it may still be what a pack put there
            if file.is(item) || old.is_some_and(|old| file.is(old)) {
                continue;
            }
            let at = |item: &Item<'_>| enabled(item.path).eq_ignore_ascii_case(enabled(&file.path));
            let reason = match at(item) || old.is_some_and(at) {
                true => ReplacedReason::Changed,
                false => ReplacedReason::OtherVersion,
            };
            self.replaced.push(ReplacedFile {
                path: file.path.clone(),
                reason,
            });
        }
        if let Source::Download(file) = &source {
            self.download = self.download.saturating_add(file.size.unwrap_or(0));
        }
        self.act(files, Some((path, source)));
    }

    /// The rest of the pack was made for this version: `mine`, installed by hand, gives way.
    fn stay(
        &mut self,
        files: &mut Files<'_>,
        item: &Item<'_>,
        mut mine: Vec<Found>,
    ) -> Result<(), PackError> {
        if mine.is_empty() {
            return Ok(());
        }
        if let Some(here) = files.find(item.path)? {
            // Off by choice, unless another version is on instead
            mine.retain(|found| !found.is_disabled());
            if mine.is_empty() || !here.is_disabled() {
                return Ok(());
            }
            mine.push(here);
        }
        mine.sort_by_key(Found::is_disabled);
        self.put(item, Some(item), &mine);
        Ok(())
    }

    /// `mine` are other versions of the mod that were installed by hand.
    fn follow(
        &mut self,
        files: &mut Files<'_>,
        item: &Item<'_>,
        old: Option<&Item<'_>>,
        mut mine: Vec<Found>,
        take: bool,
    ) -> Result<(), PackError> {
        let path = item.path;
        let here = files.find(path)?;
        let mut before = match old {
            Some(old) if old.path != path => files.find(old.path)?,
            Some(_) => here.clone(),
            None => None,
        };
        if let Some(here) = &here {
            // One file by names that differ in case
            for found in mine.iter_mut().chain(&mut before) {
                if files.key(&found.path) == files.key(&here.path) {
                    *found = here.clone();
                }
            }
        }
        let unchanged = |found: &Found| old.is_some_and(|old| found.is(old));
        if let Some(here) = here.as_ref().filter(|here| here.is(item)) {
            match before.filter(unchanged) {
                Some(before) if before != *here => self.remove(&before),
                // The pack itself switches it on or off
                Some(before)
                    if files.key(&before.successor(old, path)) != files.key(&here.path) =>
                {
                    self.put(item, old, &[before]);
                }
                _ => {}
            }
            return Ok(());
        }
        let link = |found: &Option<Found>| found.as_ref().is_some_and(|f| f.sha1.is_none());
        let occupied = here
            .as_ref()
            .is_some_and(|here| before.as_ref() != Some(here) && !mine.contains(here));
        if link(&here) || link(&before) || (occupied && !take) {
            self.keep(path, KeptReason::Occupied);
            return Ok(());
        }
        if let Some(before) = before {
            // A damaged mod is no choice of the player, unlike a setting
            if !unchanged(&before) && item.file.is_none() && !take {
                self.keep(path, KeptReason::Changed);
                return Ok(());
            }
            // One that is on, maybe instead of that of the pack, gives way as well
            mine.retain(|found| !found.is_disabled() && *found != before);
            mine.insert(0, before);
        } else if here.is_none() && mine.is_empty() && old.is_some() && !take {
            self.keep(path, KeptReason::Deleted);
            return Ok(());
        }
        if let Some(here) = here
            && !mine.contains(&here)
        {
            mine.push(here);
        }
        mine.sort_by_key(Found::is_disabled);
        self.put(item, old, &mine);
        Ok(())
    }

    fn remove(&mut self, old: &Found) {
        self.removed.push(old.path.clone());
        self.act(std::slice::from_ref(old), None);
    }

    fn act(&mut self, old: &[Found], put: Option<(String, Source)>) {
        let remove = old
            .iter()
            .filter_map(|old| Some((old.path.clone(), old.sha1.clone()?)));
        self.actions.push(Action {
            remove: remove.collect(),
            put,
        });
    }
}

fn skipped(
    old: &Record,
    files: &[PackFile],
    skip: Option<&[String]>,
) -> Result<BTreeSet<String>, PackError> {
    if let Some(skip) = skip {
        // Only for its checks
        skip_files(&mut files.iter().map(|f| f.file.clone()).collect(), skip)?;
        return Ok(skip.iter().cloned().collect());
    }
    let before: Vec<&PackFile> = old
        .files
        .iter()
        .filter(|file| old.skipped.contains(&file.file.path))
        .collect();
    let was_skipped = |file: &&PackFile| {
        file.file.optional
            && before.iter().any(|old| {
                old.file.path == file.file.path
                    || (old.project().is_some() && old.project() == file.project())
            })
    };
    Ok(files
        .iter()
        .filter(was_skipped)
        .map(|file| file.file.path.clone())
        .collect())
}

/// What each file of the new pack replaces: one of the same name, then the same one on or
/// off or in another case, then one of the same project.
fn pair<'a>(
    files: &Files<'_>,
    old: &BTreeMap<&'a str, Item<'a>>,
    new: &BTreeMap<&str, Item<'_>>,
) -> (HashMap<String, Item<'a>>, Vec<Item<'a>>) {
    let mut left = old.clone();
    let mut pairs = HashMap::new();
    for path in new.keys() {
        if let Some(item) = left.remove(path) {
            pairs.insert(path.to_string(), item);
        }
    }
    let name = |path: &str| match can_be_disabled(path) {
        true => files.key(enabled(path)),
        false => files.key(path),
    };
    let mut names: HashMap<String, &str> = left.keys().map(|path| (name(path), *path)).collect();
    for path in new.keys() {
        if !pairs.contains_key(*path)
            && let Some(item) = names.remove(&name(path)).and_then(|old| left.remove(old))
        {
            pairs.insert(path.to_string(), item);
        }
    }
    for (path, item) in new {
        if pairs.contains_key(*path) || item.project().is_none() {
            continue;
        }
        let same = left
            .values()
            .find(|old| old.project() == item.project() && old.directory() == item.directory())
            .copied();
        if let Some(old) = same {
            left.remove(old.path);
            pairs.insert(path.to_string(), old);
        }
    }
    (pairs, left.into_values().collect())
}

fn loader_of(config: &InstanceConfig) -> Result<String, InstanceError> {
    Ok(match crate::extra::instances::store::one_loader(config)? {
        Some((loader, version)) => format!("{loader} {version}"),
        None => "none".to_string(),
    })
}

fn step(from: String, to: String) -> Option<PackStep> {
    (from != to).then_some(PackStep { from, to })
}

impl Instances {
    fn with_record(&self, name: &str) -> Result<(Instance, Record, Vec<u8>), PackError> {
        let instance = self.get(name)?;
        if self.snapshots(name)?.pending() {
            return Err(InstanceError::Interrupted(name.to_string()).into());
        }
        let (record, seen) = Record::read(name, &instance.dir)?;
        Ok((instance, record, seen))
    }

    /// Compares the pack of an instance with another version of it and with the files of the
    /// instance. Changes nothing.
    pub async fn plan_pack_update(
        &self,
        name: &str,
        archive: &Path,
        options: &PackUpdateOptions,
    ) -> Result<PackPlan, PackError> {
        let (instance, old, seen) = self.with_record(name)?;
        let mut files = Files::new(&instance.dir);
        let mut opened = Archive::open(archive)?;
        let mut new = opened.record(archive)?;
        let info = opened.pack.info;
        let wanted = pack_settings(&info)?;
        let mut plan = PackPlan::new(&instance, seen);
        #[cfg(feature = "curseforge")]
        if let Some(numbered) = &opened.curseforge {
            fill_update(&mut plan, &instance.dir, numbered, &old, &mut new, options).await?;
        }
        new.skipped = skipped(&old, &new.files, options.skip.as_deref())?;

        plan.to = PackInfo {
            name: info.name,
            version: info.version_id,
        };
        plan.archive = Some(std::path::absolute(archive).map_err(PackError::io(archive))?);
        plan.backup_worlds = options.backup_worlds;
        // The settings of the instance win until the pack itself asks for others
        if old.dependencies != new.dependencies {
            let config = &instance.config;
            plan.minecraft = step(
                config.version_id.clone().unwrap_or_default(),
                wanted.version_id.clone().unwrap_or_default(),
            );
            plan.loader = step(loader_of(config)?, loader_of(&wanted)?);
            plan.settings = Some(wanted);
        }

        let (before, after) = (old.items(), new.items());
        for path in &options.take {
            if !after.contains_key(path.as_str()) {
                return Err(PackError::NoSuchFile(path.clone()));
            }
        }
        let all: Vec<Item<'_>> = before.values().chain(after.values()).copied().collect();
        let projects = after.values().filter_map(Item::project).collect();
        let (client, loader) = (plan.client(), instance.loader().map(|(l, _)| l));
        let mut own = own_mods(&mut files, &all, &projects, client, loader).await?;
        let (pairs, gone) = pair(&files, &before, &after);
        for (path, item) in &after {
            let old = pairs.get(*path);
            if files.linked(path) || old.is_some_and(|old| files.linked(old.path)) {
                if !files.is_there(item) {
                    plan.keep(path, KeptReason::Linked);
                }
                continue;
            }
            let mine = item.project().and_then(|project| own.remove(&project));
            let mine = mine.unwrap_or_default();
            let as_before =
                |old: &Item<'_>| old.path == *path && old.sha1.eq_ignore_ascii_case(item.sha1);
            if old.is_some_and(as_before) {
                plan.stay(&mut files, item, mine)?;
            } else {
                let take = options.take.iter().any(|taken| taken == path);
                plan.follow(&mut files, item, old, mine, take)?;
            }
        }
        let names: HashSet<String> = after.keys().map(|path| files.key(path)).collect();
        for item in gone {
            if files.linked(item.path) {
                if files.dir.join(item.path).exists() && !names.contains(&files.key(item.path)) {
                    plan.keep(item.path, KeptReason::Linked);
                }
                continue;
            }
            match files.find(item.path)? {
                // It is a file of the new pack now
                Some(found) if names.contains(&files.key(&found.path)) => {}
                Some(found) if found.is(&item) => plan.remove(&found),
                Some(_) => plan.keep(item.path, KeptReason::Dropped),
                None => {}
            }
        }
        new.forget_places();
        let same = new == old && plan.actions.is_empty();
        plan.record = (!same).then_some(new);
        Ok(plan)
    }

    /// Finds missing files of the pack. Changed ones are only listed in [`PackPlan::kept`]:
    /// whether they are damaged or changed on purpose cannot be told.
    pub async fn plan_pack_repair(
        &self,
        name: &str,
        options: &PackRepairOptions,
    ) -> Result<PackPlan, PackError> {
        let (instance, mut record, seen) = self.with_record(name)?;
        let mut files = Files::new(&instance.dir);
        let mut plan = PackPlan::new(&instance, seen);
        plan.repair = true;
        if let Some(archive) = &options.archive {
            if !sha1_file(archive)?.eq_ignore_ascii_case(&record.sha1) {
                return Err(PackError::WrongArchive(archive.clone()));
            }
            plan.archive = Some(std::path::absolute(archive).map_err(PackError::io(archive))?);
        }
        let (awaited, loader) = (record.awaited.len(), instance.loader().map(|(l, _)| l));
        #[cfg(feature = "curseforge")]
        let (arrived, blocked) = {
            let missing = to_ask_for(&mut files, &record, &options.files)?;
            let dir = &instance.dir;
            fill_repair(&mut plan, dir, &mut record, &missing, options, loader).await?
        };
        #[cfg(not(feature = "curseforge"))]
        let arrived: Vec<Arrived> = Vec::new();
        let items = record.items();
        for path in &options.files {
            match items.get(path.as_str()) {
                None => return Err(PackError::NoSuchFile(path.clone())),
                Some(item) if item.file.is_none() && plan.archive.is_none() => {
                    return Err(PackError::NeedsArchive(path.clone()));
                }
                Some(_) => {}
            }
        }

        let mut missing = Vec::new();
        for (path, item) in &items {
            if arrived.iter().any(|file| file.path == **path) {
                continue;
            }
            let asked = options.files.iter().any(|file| file == path);
            if files.linked(path) {
                if !files.is_there(item) {
                    plan.keep(path, KeptReason::Linked);
                }
                continue;
            }
            match files.find(path)? {
                Some(found) if found.is(item) => {}
                Some(found) if asked && found.sha1.is_some() => {
                    plan.put(item, Some(item), &[found])
                }
                Some(_) if item.file.is_some() || asked => plan.keep(path, KeptReason::Differs),
                Some(_) => {}
                None => missing.push((*item, asked)),
            }
        }
        let mut projects: HashSet<String> =
            missing.iter().filter_map(|(m, _)| m.project()).collect();
        let mut all: Vec<Item<'_>> = items.values().copied().collect();
        for file in &arrived {
            all.extend(file.before.as_ref().map(PackFile::item));
            projects.extend(items[file.path.as_str()].project());
        }
        let mut own = own_mods(&mut files, &all, &projects, plan.client(), loader).await?;
        for (item, asked) in missing {
            let upgraded = item
                .project()
                .is_some_and(|project| own.contains_key(&project));
            if upgraded && !asked {
                continue;
            }
            if item.file.is_none() && plan.archive.is_none() {
                plan.keep(item.path, KeptReason::NeedsArchive);
            } else if asked || options.files.is_empty() {
                let mine = item.project().and_then(|project| own.get(&project));
                plan.put(&item, Some(&item), mine.map_or(&[][..], Vec::as_slice));
            }
        }
        for file in &arrived {
            let item = &items[file.path.as_str()];
            if files.linked(item.path) {
                plan.keep(item.path, KeptReason::Linked);
                continue;
            }
            let mine = item.project().and_then(|project| own.remove(&project));
            let mut old = file.before.as_ref().map(PackFile::item);
            // Unlike an update, a repair brings back what was deleted
            if let Some(before) = &old
                && files.find(before.path)?.is_none()
            {
                old = None;
            }
            let mine = mine.unwrap_or_default();
            plan.follow(&mut files, item, old.as_ref(), mine, false)?;
        }
        #[cfg(feature = "curseforge")]
        still_blocked(&mut plan, &record, blocked);
        // One has come or is gone
        if record.awaited.len() < awaited {
            record.forget_places();
            plan.record = Some(record);
        }
        Ok(plan)
    }
}
