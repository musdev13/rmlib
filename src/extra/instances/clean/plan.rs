//! Deciding what is unused.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::files::{self, Area, entries, name, size, walk};
use super::proof;
use super::references::{Installed, InstanceRefs, Profile, Version, libraries};
use super::{CleanCategory, CleanDirs, CleanItem, CleanOptions, CleanPlan};
use crate::extra::instances::Instances;

use CleanCategory::{Assets, Java, Libraries, LoaderProfiles, Natives, Temporary, Versions};

const ALL: [CleanCategory; 7] = [
    Versions,
    LoaderProfiles,
    Libraries,
    Natives,
    Assets,
    Java,
    Temporary,
];

struct Planner {
    plan: CleanPlan,
}

impl Planner {
    fn refuse(&mut self, category: CleanCategory, reason: impl Into<String>) {
        if !self.refused(category) {
            self.plan.refused.push((category, reason.into()));
        }
    }

    fn refused(&self, category: CleanCategory) -> bool {
        self.plan.refused.iter().any(|(c, _)| *c == category)
    }

    fn add(&mut self, category: CleanCategory, path: PathBuf, bytes: u64) {
        self.plan.items.push(CleanItem {
            category,
            path,
            bytes,
        });
    }

    fn file(&mut self, category: CleanCategory, path: PathBuf) {
        let bytes = size(&path);
        self.add(category, path, bytes);
    }
}

fn resolved(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn overlap(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// Why the directory `dir` must not be cleaned, whatever is in it.
/// `given` is the path as configured, before links were resolved.
fn unsafe_root(given: &Path, dir: &Path, others: &[PathBuf]) -> Option<String> {
    if !dir.is_absolute() || dir.parent().is_none() {
        return Some(format!("{} is not a directory of its own", dir.display()));
    }
    let home = resolved(&musutils::fs::expand("~"));
    if home.starts_with(dir) {
        return Some(format!("{} holds the home directory", dir.display()));
    }
    let vanilla = resolved(&musutils::fs::expand("~/.minecraft"));
    if overlap(dir, &vanilla) {
        return Some(format!("{} is a part of ~/.minecraft", dir.display()));
    }
    if let Some(reason) = proof::foreign(given).or_else(|| proof::foreign(dir)) {
        return Some(reason);
    }
    others
        .iter()
        .find(|other| overlap(dir, other))
        .map(|other| format!("{} overlaps {}", dir.display(), other.display()))
}

/// The versions that stay.
fn kept_versions<'a>(
    installed: &'a Installed,
    refs: &InstanceRefs,
    options: &CleanOptions,
) -> Vec<&'a Version> {
    let mut kept: Vec<bool> = installed
        .versions
        .iter()
        .map(|v| {
            !options.versions || v.own.is_none() || refs.versions.contains(&v.id) || !v.official()
        })
        .collect();
    // What a kept version is built on stays too
    loop {
        let parents: HashSet<&str> = installed
            .versions
            .iter()
            .zip(&kept)
            .filter(|(_, kept)| **kept)
            .flat_map(|(v, _)| v.parents())
            .collect();
        let mut changed = false;
        for (version, kept) in installed.versions.iter().zip(&mut kept) {
            if !*kept && parents.contains(version.id.as_str()) {
                *kept = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    installed
        .versions
        .iter()
        .zip(kept)
        .filter_map(|(v, kept)| kept.then_some(v))
        .collect()
}

fn keeps_profile(
    profile: &Profile,
    installed: &Installed,
    refs: &InstanceRefs,
    options: &CleanOptions,
) -> bool {
    let used = [Some(profile.release.clone()), None].into_iter().any(|r| {
        refs.loaders
            .contains(&(profile.loader, profile.minecraft.clone(), r))
    });
    // Without its game version a profile cannot be started
    let orphan = !installed.versions.iter().any(|v| v.id == profile.minecraft)
        && !installed.unknown.contains(&profile.minecraft);
    profile.own.is_none() || used || !(options.versions || orphan) || !proof::profile(profile)
}

struct Context<'a> {
    dirs: CleanDirs,
    installed: &'a Installed,
    refs: InstanceRefs,
    kept: Vec<&'a Version>,
    kept_profiles: Vec<&'a Profile>,
    removed_versions: Vec<&'a Version>,
    removed_profiles: Vec<&'a Profile>,
}

impl Planner {
    fn versions(&mut self, context: &Context<'_>) {
        if !self.refused(Versions) {
            for version in &context.removed_versions {
                let Some(dir) = &version.own else { continue };
                let bytes = ["json", "jar"]
                    .iter()
                    .map(|ext| size(&dir.join(format!("{}.{ext}", version.id))))
                    .sum();
                self.add(Versions, dir.clone(), bytes);
            }
        }
        if !self.refused(LoaderProfiles) {
            for profile in &context.removed_profiles {
                if let Some(file) = &profile.own {
                    self.file(LoaderProfiles, file.clone());
                }
            }
        }
    }

    /// One library tree: `loader` is `None` for the libraries of the game itself.
    fn library_tree(&mut self, context: &Context<'_>, loader: Option<&str>) {
        let root = match loader {
            Some(loader) => context.dirs.libs.join("modloaders").join(loader),
            None => context.dirs.libs.clone(),
        };
        if !root.is_dir() || (loader.is_some() && root.canonicalize().ok() != Some(root.clone())) {
            return;
        }
        let descriptions = |versions: &[&Version], profiles: &[&Profile]| -> Vec<Value> {
            match loader {
                None => versions.iter().map(|v| v.json.clone()).collect(),
                Some(loader) => profiles
                    .iter()
                    .filter(|p| p.loader == loader)
                    .map(|p| p.json.clone())
                    .collect(),
            }
        };
        let kept = descriptions(&context.kept, &context.kept_profiles);
        let mut needed = HashSet::new();
        for json in &kept {
            match libraries(json) {
                Ok(paths) => needed.extend(paths),
                Err(e) => return self.refuse(Libraries, e),
            }
        }
        // The NeoForge installer makes files that no description lists, and so may
        // custom versions such as Forge: then only listed files are known to be unused
        let listed_only = match loader {
            Some("neoforge") => !kept.is_empty(),
            Some(_) => false,
            None => kept.iter().any(|json| {
                !json["inheritsFrom"].is_null()
                    || json["arguments"].to_string().contains("library_directory")
            }),
        };
        let mut dropped = HashSet::new();
        for json in descriptions(&context.removed_versions, &context.removed_profiles) {
            dropped.extend(libraries(&json).unwrap_or_default());
        }
        walk(&root, &mut |path| {
            let Ok(relative) = path.strip_prefix(&root) else {
                return;
            };
            let parts: Vec<_> = relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect();
            // Files of the root are not libraries: `authlib-injector.jar` lives there
            let top = parts.first().map(|p| p.as_ref()).unwrap_or_default();
            let other_tree = loader.is_none() && (top == "modloaders" || top == "natives");
            // A jar anywhere else was not put there by the launcher
            if other_tree || !proof::maven_jar(&parts) {
                return;
            }
            let relative = parts.join("/");
            if !needed.contains(&relative) && (!listed_only || dropped.contains(&relative)) {
                self.file(Libraries, path);
            }
        });
    }

    fn natives(&mut self, context: &Context<'_>) {
        let mut needed: BTreeSet<&str> = context
            .installed
            .unknown
            .iter()
            .map(String::as_str)
            .collect();
        needed.extend(context.refs.versions.iter().map(String::as_str));
        for version in &context.kept {
            needed.insert(&version.id);
            needed.extend(version.parents());
        }
        let root = context.dirs.libs.join("natives");
        if root.canonicalize().ok() != Some(root.clone()) {
            return;
        }
        for (path, kind) in entries(&root) {
            // Only for a game version: a folder of the user's own keeps its files
            if kind.is_dir()
                && !needed.contains(name(&path))
                && proof::version_id(name(&path))
                && proof::natives(&path)
            {
                self.file(Natives, path);
            }
        }
    }

    fn assets(&mut self, context: &Context<'_>) {
        let indexes = context.dirs.assets.join("indexes");
        if indexes.canonicalize().ok() != Some(indexes.clone()) {
            return;
        }
        // Index ids, and whether the index must be there to know its objects
        let mut needed: BTreeMap<&str, bool> = BTreeMap::new();
        for version in &context.kept {
            if let Some(id) = version.json["assetIndex"]["id"]
                .as_str()
                .or_else(|| version.json["assets"].as_str())
            {
                *needed.entry(id).or_default() |= version.shared;
            }
        }
        let mut objects = HashSet::new();
        for (id, required) in &needed {
            let path = indexes.join(format!("{id}.json"));
            if !required && path.symlink_metadata().is_err() {
                continue;
            }
            let index = std::fs::read(&path)
                .ok()
                .filter(|_| path.is_file())
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
            let Some(list) = index.as_ref().and_then(|i| i["objects"].as_object()) else {
                return self.refuse(
                    Assets,
                    format!(
                        "the asset index {} is missing or unreadable",
                        path.display()
                    ),
                );
            };
            for object in list.values() {
                let Some(hash) = object["hash"].as_str() else {
                    return self.refuse(Assets, format!("{}: no hash", path.display()));
                };
                objects.insert(hash.to_ascii_lowercase());
            }
        }
        let dropped: HashSet<&str> = context
            .removed_versions
            .iter()
            .filter_map(|v| v.json["assetIndex"]["id"].as_str())
            .collect();
        for (path, kind) in entries(&indexes) {
            if kind.is_file()
                && let Some(id) = name(&path).strip_suffix(".json")
                && !id.starts_with('.')
                && !needed.contains_key(id)
                && (proof::index_id(id) || dropped.contains(id))
                && proof::asset_index(&path)
            {
                self.file(Assets, path);
            }
        }
        let root = context.dirs.assets.join("objects");
        if root.canonicalize().ok() != Some(root.clone()) {
            return;
        }
        for (prefix, kind) in entries(&root) {
            let two = name(&prefix);
            if !kind.is_dir() || two.len() != 2 || !two.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            for (path, kind) in entries(&prefix) {
                let hash = name(&path);
                if kind.is_file()
                    && hash.len() == 40
                    && hash.bytes().all(|b| b.is_ascii_hexdigit())
                    && hash.starts_with(name(&prefix))
                    && !objects.contains(&hash.to_ascii_lowercase())
                    && proof::object(&path, hash)
                {
                    self.file(Assets, path);
                }
            }
        }
    }

    fn java(&mut self, context: &Context<'_>) {
        let mut components = BTreeSet::new();
        let mut majors = BTreeSet::new();
        let jsons = context
            .kept
            .iter()
            .map(|v| &v.json)
            .chain(context.kept_profiles.iter().map(|p| &p.json));
        for json in jsons {
            // Who inherits takes the Java of the parent
            if json["javaVersion"].is_null() && !json["inheritsFrom"].is_null() {
                continue;
            }
            let required = crate::core::java::required_java(json);
            components.insert(required.component);
            majors.insert(required.major);
        }
        #[cfg(feature = "server")]
        for required in &context.refs.server_java {
            components.insert(required.component.clone());
            majors.insert(required.major);
        }
        let chosen: Vec<PathBuf> = context
            .refs
            .java
            .iter()
            .map(|java| resolved(&musutils::fs::expand(java)))
            .collect();
        for (path, kind) in entries(&context.dirs.runtime) {
            let component = name(&path);
            // Only what the launcher installed completely
            if !kind.is_dir() || !proof::runtime(&path) {
                continue;
            }
            let other_build = majors.iter().any(|major| {
                component == format!("adoptium-java-{major}")
                    || component == format!("openjdk-{major}")
            });
            let selected = context
                .refs
                .java
                .iter()
                .any(|java| java.as_os_str() == component)
                || chosen.iter().any(|java| java.starts_with(&path));
            if !components.contains(component) && !other_build && !selected {
                self.file(Java, path);
            }
        }
    }
}

pub(super) fn plan(instances: &Instances, dirs: &CleanDirs, options: &CleanOptions) -> CleanPlan {
    let mut planner = Planner {
        plan: CleanPlan::default(),
    };
    let given = [&dirs.versions, &dirs.libs, &dirs.assets, &dirs.runtime];
    let dirs = CleanDirs {
        versions: resolved(&dirs.versions),
        libs: resolved(&dirs.libs),
        assets: resolved(&dirs.assets),
        runtime: resolved(&dirs.runtime),
        auth: resolved(&dirs.auth),
    };
    let shared = [&dirs.versions, &dirs.libs, &dirs.assets, &dirs.runtime];
    let protected = [
        Some(resolved(instances.root())),
        Some(dirs.auth.clone()),
        #[cfg(feature = "server")]
        crate::core::config::get_servers_path()
            .ok()
            .map(|path| resolved(&musutils::fs::expand(path))),
    ];
    let mut usable = [false; 4];
    let users: [&[CleanCategory]; 4] = [
        &[Versions, LoaderProfiles],
        &[Libraries, Natives],
        &[Assets],
        &[Java],
    ];
    for (i, dir) in shared.iter().enumerate() {
        let others: Vec<PathBuf> = shared
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, d)| (*d).clone())
            .chain(protected.iter().flatten().cloned())
            .collect();
        match unsafe_root(given[i], dir, &others) {
            Some(reason) => {
                for category in users[i] {
                    planner.refuse(*category, reason.clone());
                }
            }
            None => usable[i] = dir.is_dir(),
        }
    }

    let refs = InstanceRefs::read(instances);
    if let Some(reason) = refs.unreadable.first() {
        for category in ALL {
            if category != Temporary {
                planner.refuse(category, format!("an instance cannot be read: {reason}"));
            }
        }
    }
    #[cfg(feature = "server")]
    if let Some(reason) = refs.unreadable_servers.first() {
        planner.refuse(Java, format!("a server cannot be read: {reason}"));
    }
    let installed = Installed::read(&dirs.versions, &refs.version_dirs);
    if let Some(reason) = installed.broken_versions.first() {
        for category in [Versions, LoaderProfiles, Libraries, Natives, Assets, Java] {
            planner.refuse(category, format!("a version cannot be read: {reason}"));
        }
    }
    if let Some(reason) = installed.broken_profiles.first() {
        for category in [LoaderProfiles, Libraries, Java] {
            planner.refuse(
                category,
                format!("a loader profile cannot be read: {reason}"),
            );
        }
    }
    // A wrong versions_path must not make everything look unused
    if installed.versions.is_empty() {
        for category in [LoaderProfiles, Libraries, Natives, Assets, Java] {
            planner.refuse(
                category,
                format!("no installed version found in {}", dirs.versions.display()),
            );
        }
    }

    // A directory that is left alone keeps its versions, and with them what they need
    let mut options = options.clone();
    options.versions &= usable[0] && !planner.refused(Versions);
    let options = &options;
    let kept = kept_versions(&installed, &refs, options);
    let kept_ids: HashSet<*const Version> = kept.iter().map(|v| *v as *const Version).collect();
    let removed_versions = installed
        .versions
        .iter()
        .filter(|v| !kept_ids.contains(&(*v as *const Version)))
        .collect();
    let (kept_profiles, removed_profiles) = installed
        .profiles
        .iter()
        .partition(|p| !usable[0] || keeps_profile(p, &installed, &refs, options));
    let context = Context {
        dirs: dirs.clone(),
        installed: &installed,
        refs,
        kept,
        kept_profiles,
        removed_versions,
        removed_profiles,
    };

    if usable[0] {
        planner.versions(&context);
    }
    if usable[1] && !planner.refused(Libraries) {
        for loader in [
            None,
            Some("fabric"),
            Some("quilt"),
            Some("neoforge"),
            Some("forge"),
        ] {
            planner.library_tree(&context, loader);
        }
    }
    if usable[1] && !planner.refused(Natives) {
        planner.natives(&context);
    }
    if usable[2] && !planner.refused(Assets) {
        planner.assets(&context);
    }
    if usable[3] && !planner.refused(Java) {
        planner.java(&context);
    }
    for (i, dir) in shared.iter().enumerate() {
        if usable[i] {
            let area = [Area::Versions, Area::Libraries, Area::Assets, Area::Runtime][i];
            files::temporary(dir, area, &mut |path| planner.file(Temporary, path));
        }
    }
    if usable[0] {
        for path in files::installer_leftovers(&dirs.versions) {
            planner.file(Temporary, path);
        }
    }
    // A refusal that came up half way drops what was already listed
    let refused: Vec<_> = planner.plan.refused.iter().map(|(c, _)| *c).collect();
    planner
        .plan
        .items
        .retain(|item| !refused.contains(&item.category));
    planner.plan
}
