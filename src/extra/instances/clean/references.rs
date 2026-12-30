//! What the installed versions, loader profiles and instances refer to.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::files::{entries, name};
use super::proof;
use crate::core::types::build_maven_path;
use crate::core::version::install::sha1_file;
use crate::extra::instances::Instances;
use crate::extra::profiles::{DEFAULT_INSTANCE_FILE, InstanceConfig, load_instance};

#[derive(Default)]
pub(super) struct InstanceRefs {
    /// Game versions that instances start.
    pub versions: BTreeSet<String>,
    /// `(loader, game version, release)`; a release of `None` stands for all.
    pub loaders: BTreeSet<(&'static str, String, Option<String>)>,
    pub java: Vec<PathBuf>,
    /// Version directories of single instances: read, never cleaned.
    pub version_dirs: BTreeSet<PathBuf>,
    /// Why the instances are not fully known.
    pub unreadable: Vec<String>,
    /// The Java that servers run on, beside that chosen in `java`.
    #[cfg(feature = "server")]
    pub server_java: Vec<crate::core::java::JavaRequirement>,
    /// The same for servers, which need nothing else.
    #[cfg(feature = "server")]
    pub unreadable_servers: Vec<String>,
}

impl InstanceRefs {
    fn add(&mut self, path: &Path, config: InstanceConfig) {
        let config = config.resolved_in(path.parent().unwrap_or(path));
        if let Some(dir) = &config.versions {
            let dir = musutils::fs::expand(dir);
            if dir.is_absolute() && dir.is_dir() {
                self.version_dirs.insert(dir);
            } else {
                self.unreadable.push(format!(
                    "{}: its versions directory {} cannot be read",
                    path.display(),
                    dir.display()
                ));
            }
        }
        if let Some(java) = config.java {
            self.java.push(java);
        }
        let Some(version) = config.version_id else {
            return;
        };
        for (loader, release) in [
            ("fabric", config.fabric),
            ("quilt", config.quilt),
            ("neoforge", config.neoforge),
            ("forge", config.forge),
        ] {
            if let Some(release) = release {
                let release = (release != "latest").then_some(release);
                self.loaders.insert((loader, version.clone(), release));
            }
        }
        self.versions.insert(version);
    }

    pub(super) fn read(instances: &Instances) -> Self {
        let mut refs = Self::default();
        let mut files = Vec::new();
        refs.list(instances.root(), &mut files);
        // With another directory for this run, the configured instances still
        // need their files
        match crate::core::config::configured_instances_path() {
            Ok(path) => {
                let configured = musutils::fs::expand(path);
                if configured != instances.root() {
                    refs.list(&configured, &mut files);
                }
            }
            Err(e) => refs.unreadable.push(format!("paths.json: {e}")),
        }
        // `rml run --instance-output` saves here by default
        let vanilla = musutils::fs::expand("~/.minecraft").join(DEFAULT_INSTANCE_FILE);
        if vanilla.symlink_metadata().is_ok() {
            files.push(vanilla);
        }
        for file in files {
            match load_instance(&file) {
                Ok(config) => refs.add(&file, config),
                Err(e) => refs.unreadable.push(format!("{}: {e}", file.display())),
            }
        }
        #[cfg(feature = "server")]
        refs.servers();
        refs
    }

    #[cfg(feature = "server")]
    fn servers(&mut self) {
        use crate::core::config::{configured_servers_path, get_servers_path};
        // With another directory for this run, the configured servers still need theirs
        let mut roots = BTreeSet::new();
        for path in [get_servers_path(), configured_servers_path()] {
            match path {
                Ok(path) => {
                    roots.insert(musutils::fs::expand(path));
                }
                Err(e) => self.unreadable_servers.push(format!("paths.json: {e}")),
            }
        }
        for root in roots {
            match crate::extra::server::java_in_use(&root) {
                Ok((chosen, required)) => {
                    self.java.extend(chosen);
                    self.server_java.extend(required);
                }
                Err(e) => self.unreadable_servers.push(e.to_string()),
            }
        }
    }

    /// Adds the `rml.json` of every instance of `root` to `files`.
    fn list(&mut self, root: &Path, files: &mut Vec<PathBuf>) {
        let listing = match std::fs::read_dir(root) {
            Ok(listing) => listing.collect::<Result<Vec<_>, _>>(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e),
        };
        let listing = match listing {
            Ok(listing) => listing,
            Err(e) => {
                self.unreadable.push(format!("{}: {e}", root.display()));
                return;
            }
        };
        files.extend(
            listing
                .iter()
                // Instances being made or deleted have hidden names
                .filter(|entry| !entry.file_name().to_string_lossy().starts_with(".rml-"))
                .map(|entry| entry.path().join(DEFAULT_INSTANCE_FILE))
                .filter(|file| file.symlink_metadata().is_ok()),
        );
    }
}

pub(super) struct Version {
    pub id: String,
    /// The directory, if it is in the shared versions directory and not a link.
    pub own: Option<PathBuf>,
    pub shared: bool,
    pub json: Value,
}

impl Version {
    /// Whether it can be downloaded again, so that removing it loses nothing. A
    /// client that is not the described one, such as a patched jar, cannot.
    pub(super) fn official(&self) -> bool {
        let client = &self.json["downloads"]["client"];
        let Some(dir) = &self.own else { return false };
        // A name of our own choosing may hold what we changed
        if !proof::version_id(&self.id)
            || self.json["id"] != self.id.as_str()
            || !self.json["inheritsFrom"].is_null()
            || !self.json["jar"].is_null()
            || !client["url"].is_string()
        {
            return false;
        }
        let jar = dir.join(format!("{}.jar", self.id));
        jar.symlink_metadata().is_err()
            || client["sha1"].as_str().is_some_and(|expected| {
                jar.is_file()
                    && sha1_file(&jar).is_ok_and(|actual| actual.eq_ignore_ascii_case(expected))
            })
    }

    pub(super) fn parents(&self) -> impl Iterator<Item = &str> {
        ["inheritsFrom", "jar"]
            .into_iter()
            .filter_map(|key| self.json[key].as_str())
    }
}

pub(super) struct Profile {
    pub loader: &'static str,
    pub minecraft: String,
    pub release: String,
    /// The file, if it is in the shared versions directory and no link leads to it.
    pub own: Option<PathBuf>,
    pub json: Value,
}

#[derive(Default)]
pub(super) struct Installed {
    pub versions: Vec<Version>,
    /// Directories without a version JSON: not understood, so nothing of theirs goes.
    pub unknown: BTreeSet<String>,
    pub profiles: Vec<Profile>,
    pub broken_versions: Vec<String>,
    pub broken_profiles: Vec<String>,
}

fn read_json(path: &Path) -> Result<Value, String> {
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    // Never a pipe: opening one would block
    if !path.is_file() {
        return Err(fail(&"not a file"));
    }
    let bytes = std::fs::read(path).map_err(|e| fail(&e))?;
    let json: Value = serde_json::from_slice(&bytes).map_err(|e| fail(&e))?;
    if json.is_object() {
        Ok(json)
    } else {
        Err(fail(&"not a version description"))
    }
}

// Listing errors must not look like an empty directory
fn list(dir: &Path, broken: &mut Vec<String>) -> Vec<(PathBuf, std::fs::FileType)> {
    match std::fs::read_dir(dir) {
        Ok(_) => entries(dir),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => {
            broken.push(format!("{}: {e}", dir.display()));
            Vec::new()
        }
    }
}

impl Installed {
    pub(super) fn read(shared: &Path, others: &BTreeSet<PathBuf>) -> Self {
        let mut out = Self::default();
        out.scan(shared, true);
        for dir in others {
            if dir != shared {
                out.scan(dir, false);
            }
        }
        out
    }

    fn scan(&mut self, dir: &Path, shared: bool) {
        let mut broken = Vec::new();
        for (path, kind) in list(dir, &mut broken) {
            let id = name(&path).to_string();
            if id == "modloaders" || !path.is_dir() {
                continue;
            }
            let file = path.join(format!("{id}.json"));
            if file.symlink_metadata().is_err() {
                self.unknown.insert(id);
                continue;
            }
            match read_json(&file) {
                Ok(json) => self.versions.push(Version {
                    own: (shared && kind.is_dir()).then(|| path.clone()),
                    shared,
                    id,
                    json,
                }),
                Err(e) => broken.push(e),
            }
        }
        self.broken_versions.append(&mut broken);

        let loaders = dir.join("modloaders");
        let own = |path: &Path| {
            // No part of the way below the versions directory is a link
            let linked = path
                .ancestors()
                .take_while(|p| *p != dir)
                .any(Path::is_symlink);
            (shared && !linked).then(|| path.to_path_buf())
        };
        let mut found: BTreeMap<PathBuf, (&'static str, String, String)> = BTreeMap::new();
        for loader in ["fabric", "quilt", "neoforge", "forge"] {
            for (game, _) in list(&loaders.join(loader), &mut broken) {
                let minecraft = name(&game).to_string();
                // Left by the NeoForge or Forge installer
                if minecraft.starts_with('.') || !game.is_dir() {
                    continue;
                }
                for (path, _) in list(&game, &mut broken) {
                    let (file, release) = if loader != "neoforge" {
                        let Some(release) = name(&path).strip_suffix(".json") else {
                            continue;
                        };
                        if release.starts_with('.') {
                            continue;
                        }
                        (path.clone(), release.to_string())
                    } else {
                        let release = name(&path).to_string();
                        let file = path.join(format!("{release}.json"));
                        if file.symlink_metadata().is_err() {
                            continue;
                        }
                        (file, release)
                    };
                    found.insert(file, (loader, minecraft.clone(), release));
                }
            }
        }
        for (file, (loader, minecraft, release)) in found {
            match read_json(&file) {
                Ok(json) => self.profiles.push(Profile {
                    loader,
                    minecraft,
                    release,
                    own: own(&file),
                    json,
                }),
                Err(e) => broken.push(e),
            }
        }
        self.broken_profiles.append(&mut broken);
    }
}

/// Every library file a version description can ask for, on any system.
pub(super) fn libraries(json: &Value) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for library in json["libraries"].as_array().into_iter().flatten() {
        let before = out.len();
        let coordinates = library["name"].as_str();
        let downloads = &library["downloads"];
        let listed = std::iter::once(&downloads["artifact"]).chain(
            downloads["classifiers"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(_, v)| v),
        );
        out.extend(listed.filter_map(|item| item["path"].as_str().map(str::to_string)));
        out.extend(library["path"].as_str().map(str::to_string));
        if let Some(coordinates) = coordinates {
            out.extend(build_maven_path(coordinates, None));
            let classifiers = downloads["classifiers"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(key, _)| key.clone());
            let natives = library["natives"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(_, v)| v.as_str())
                .flat_map(|v| {
                    ["32", "64", "arm32", "arm64"].map(|arch| v.replace("${arch}", arch))
                });
            for classifier in classifiers.chain(natives) {
                out.extend(build_maven_path(coordinates, Some(&classifier)));
            }
        }
        if out.len() == before {
            return Err(format!("a library without a file: {coordinates:?}"));
        }
    }
    // Forge finds them without the classpath
    let files = json["files"].as_array().into_iter().flatten();
    out.extend(files.filter_map(|file| file["path"].as_str().map(str::to_string)));
    Ok(out)
}
