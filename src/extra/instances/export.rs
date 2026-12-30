//! Writing an instance as a Modrinth `.mrpack`.
//!
//! Only the parts of an instance that make up a modpack are read: mods, their
//! settings, resource and shader packs, and the game options. Worlds, logs,
//! screenshots, snapshots, backups, accounts and `rml.json` never leave the
//! instance, also when asked for. Links are not followed.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs::File;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};
use zip::write::SimpleFileOptions;

use super::error::InstanceError;
use super::store::{Instance, Instances};
use crate::core::config::Paths;
use crate::core::disk::check_space;
use crate::extra::modrinth::hash::{sha1_file, sha512_file};
use crate::extra::modrinth::version::versions_from_hashes;
use crate::extra::modrinth::{ModrinthError, Version};
use crate::extra::profiles::DEFAULT_INSTANCE_FILE;

const DIRECTORIES: [&str; 7] = [
    "mods",
    "config",
    "defaultconfigs",
    "resourcepacks",
    "shaderpacks",
    "kubejs",
    "scripts",
];
const FILES: [&str; 3] = ["options.txt", "optionsof.txt", "optionsshaders.txt"];
/// Top entries of an instance that hold worlds, records of play or the launcher's own data.
const PRIVATE_TOP: [&str; 10] = [
    "saves",
    "logs",
    "screenshots",
    "crash-reports",
    "backups",
    "rml-backups",
    "rml-playtime",
    DEFAULT_INSTANCE_FILE,
    "ely",
    "ms",
];
/// Names that hold accounts or tokens wherever they are.
const PRIVATE_NAMES: [&str; 8] = [
    "ely-site.json",
    "usercache.json",
    "usernamecache.json",
    "launcher_accounts.json",
    "launcher_profiles.json",
    "accounts.json",
    "session.lock",
    DEFAULT_INSTANCE_FILE,
];
/// Lines of the game options that say where the player plays or what hardware they use.
const PRIVATE_OPTIONS: [&[u8]; 2] = [b"lastServer:", b"soundDevice:"];
const LOOKUP_BATCH: usize = 500;
const DEFAULT_VERSION: &str = "1.0.0";

#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct ExportOptions {
    /// The version of the pack; else the one of the pack the instance came from, else 1.0.0.
    pub version: Option<String>,
    /// More files or directories of the instance, as paths relative to it.
    pub include: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ExportReport {
    pub path: PathBuf,
    /// Files the pack downloads from Modrinth.
    pub linked: usize,
    /// Files stored in the pack.
    pub overrides: usize,
    /// Links, special files and names that are not text: not in the pack.
    pub skipped: Vec<PathBuf>,
}

#[derive(Debug)]
#[non_exhaustive]
pub enum ExportError {
    Instance(InstanceError),
    Modrinth(ModrinthError),
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Zip(zip::result::ZipError),
    /// An included path that does not exist, leads outside or is private.
    Include {
        path: PathBuf,
        reason: &'static str,
    },
    /// The instance does not name exact versions of the game and the loader.
    Version(String),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExportError::Instance(e) => write!(f, "{e}"),
            ExportError::Modrinth(e) => write!(f, "cannot look up files on Modrinth: {e}"),
            ExportError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            ExportError::Zip(e) => write!(f, "cannot write the pack: {e}"),
            ExportError::Include { path, reason } => {
                write!(f, "cannot include {}: {reason}", path.display())
            }
            ExportError::Version(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for ExportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ExportError::Instance(e) => Some(e),
            ExportError::Modrinth(e) => Some(e),
            ExportError::Io { source, .. } => Some(source),
            ExportError::Zip(e) => Some(e),
            _ => None,
        }
    }
}

impl From<InstanceError> for ExportError {
    fn from(e: InstanceError) -> Self {
        ExportError::Instance(e)
    }
}

impl From<ModrinthError> for ExportError {
    fn from(e: ModrinthError) -> Self {
        ExportError::Modrinth(e)
    }
}

impl From<zip::result::ZipError> for ExportError {
    fn from(e: zip::result::ZipError) -> Self {
        ExportError::Zip(e)
    }
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> ExportError {
    let path = path.to_path_buf();
    move |source| ExportError::Io { path, source }
}

/// The `dependencies` of the manifest.
fn dependencies(instance: &Instance) -> Result<BTreeMap<&'static str, String>, ExportError> {
    let config = &instance.config.resolved_in(&instance.dir);
    let version = |text: String| Err(ExportError::Version(text));
    let Some(minecraft) = &config.version_id else {
        return version("the instance has no Minecraft version".into());
    };
    let versions = match &config.versions {
        Some(path) => musutils::fs::expand(path),
        None => Paths::load()
            .map_err(InstanceError::from)?
            .versions_pathbuf(),
    };
    let custom = std::fs::read(versions.join(minecraft).join(format!("{minecraft}.json")))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|json| !json["inheritsFrom"].is_null());
    if custom {
        return version(format!(
            "{minecraft} is a custom version: a modpack needs a Minecraft release or snapshot"
        ));
    }
    let mut out = BTreeMap::from([("minecraft", minecraft.clone())]);
    for (key, loader) in [
        ("fabric-loader", &config.fabric),
        ("quilt-loader", &config.quilt),
        ("neoforge", &config.neoforge),
        ("forge", &config.forge),
    ] {
        let Some(loader) = loader else { continue };
        if loader == "latest" {
            return version(format!(
                "no {key} release is chosen yet: run `rml run` once or set an exact version"
            ));
        }
        // NeoForge releases for 1.20.1 carry the game version in their name
        let prefix = format!("{minecraft}-");
        let release = loader.strip_prefix(&prefix).unwrap_or(loader);
        out.insert(key, release.to_string());
    }
    Ok(out)
}

struct Entry {
    /// `/`-separated, relative to the instance.
    name: String,
    path: PathBuf,
}

/// Account directories that lie inside the instance.
fn private_dirs(instance: &Instance) -> Vec<PathBuf> {
    let own = instance.config.resolved_in(&instance.dir).auth_path;
    let shared = Paths::load().ok().map(|paths| paths.auth_pathbuf());
    let Ok(root) = instance.dir.canonicalize() else {
        return Vec::new();
    };
    own.into_iter()
        .chain(shared)
        .filter_map(|path| musutils::fs::expand(path).canonicalize().ok())
        .flat_map(|path| match path.strip_prefix(&root) {
            // The instance is the account directory
            Ok(inside) if inside.as_os_str().is_empty() => {
                vec![instance.dir.join("ely"), instance.dir.join("ms")]
            }
            Ok(inside) => vec![instance.dir.join(inside)],
            Err(_) => Vec::new(),
        })
        .collect()
}

fn private_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    PRIVATE_NAMES.contains(&name.as_str())
        || name.ends_with(".log")
        || name.ends_with(".log.gz")
        || name.starts_with("hs_err_pid")
        || name.starts_with(".rml")
        // Left by interrupted downloads and `resman remove`
        || name.contains(".part-")
        || name.ends_with(".removed")
}

struct Walk<'a> {
    private: &'a [PathBuf],
    entries: BTreeMap<String, PathBuf>,
    skipped: Vec<PathBuf>,
}

impl Walk<'_> {
    fn visit(&mut self, path: PathBuf, name: String) -> Result<(), ExportError> {
        if self.private.iter().any(|p| path.starts_with(p)) {
            return Ok(());
        }
        let kind = path.symlink_metadata().map_err(io(&path))?.file_type();
        if kind.is_dir() {
            for entry in std::fs::read_dir(&path).map_err(io(&path))? {
                let entry = entry.map_err(io(&path))?;
                match entry.file_name().into_string() {
                    // A backslash would be another directory on Windows
                    Ok(child) if !child.contains('\\') => {
                        if !private_name(&child) {
                            self.visit(entry.path(), format!("{name}/{child}"))?;
                        }
                    }
                    _ => self.skipped.push(entry.path()),
                }
            }
        } else if kind.is_file() {
            self.entries.insert(name, path);
        } else {
            self.skipped.push(path);
        }
        Ok(())
    }
}

/// The `--include` path as the name it has in the pack.
fn included(instance: &Instance, path: &Path) -> Result<(PathBuf, String), ExportError> {
    let refuse = |reason| ExportError::Include {
        path: path.to_path_buf(),
        reason,
    };
    let mut parts = Vec::new();
    let mut full = instance.dir.clone();
    for component in path.components() {
        match component {
            Component::CurDir => continue,
            Component::Normal(part) => {
                let part = part
                    .to_str()
                    .ok_or_else(|| refuse("the name is not text"))?;
                if private_name(part) {
                    return Err(refuse("it holds private or temporary data"));
                }
                full.push(part);
                parts.push(part);
            }
            _ => return Err(refuse("give a path inside the instance, without '..'")),
        }
        match full.symlink_metadata() {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(refuse("links are not followed"));
            }
            Ok(_) => {}
            Err(_) => return Err(refuse("there is no such file")),
        }
    }
    let Some(top) = parts.first() else {
        return Err(refuse("the whole instance cannot be included"));
    };
    let top = top.to_ascii_lowercase();
    if PRIVATE_TOP.contains(&top.as_str()) || top.starts_with(".rml") {
        return Err(refuse(
            "worlds, logs, screenshots, backups and accounts are never exported",
        ));
    }
    Ok((full, parts.join("/")))
}

fn collect(instance: &Instance, include: &[PathBuf]) -> Result<Walk<'static>, ExportError> {
    let private = private_dirs(instance);
    let mut walk = Walk {
        private: &private,
        entries: BTreeMap::new(),
        skipped: Vec::new(),
    };
    for name in DIRECTORIES.iter().chain(&FILES) {
        let path = instance.dir.join(name);
        if path.symlink_metadata().is_ok() {
            walk.visit(path, name.to_string())?;
        }
    }
    for path in include {
        let (full, name) = included(instance, path)?;
        if private.iter().any(|p| full.starts_with(p)) {
            return Err(ExportError::Include {
                path: path.clone(),
                reason: "it holds accounts",
            });
        }
        walk.visit(full, name)?;
    }
    Ok(Walk {
        private: &[],
        entries: walk.entries,
        skipped: walk.skipped,
    })
}

/// Whether a file of the pack holds game options, wherever it is.
fn is_options(name: &str) -> bool {
    let file = name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();
    file.starts_with("options") && file.ends_with(".txt")
}

/// The options without the private lines; everything else stays byte for byte.
fn public_options(text: &[u8]) -> Vec<u8> {
    text.split_inclusive(|byte| *byte == b'\n')
        .filter(|line| {
            let line = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line);
            !PRIVATE_OPTIONS.iter().any(|key| line.starts_with(key))
        })
        .flatten()
        .copied()
        .collect()
}

fn is_jar(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.strip_suffix(".disabled").unwrap_or(&name);
    name.starts_with("mods/") && name.ends_with(".jar")
}

/// The manifest entry of a file that Modrinth serves exactly as it is here.
fn linked(entry: &Entry, sha1: &str, version: &Version) -> Result<Option<Value>, ExportError> {
    let Some(file) = version.files.iter().find(|file| {
        file.hashes
            .sha1
            .as_deref()
            .is_some_and(|h| h.eq_ignore_ascii_case(sha1))
    }) else {
        return Ok(None);
    };
    if !(file.url.starts_with("https://") || file.url.starts_with("http://")) {
        return Ok(None);
    }
    let size = entry.path.metadata().map_err(io(&entry.path))?.len();
    let sha512 = sha512_file(&entry.path)?;
    if file
        .hashes
        .sha512
        .as_deref()
        .is_some_and(|h| !h.eq_ignore_ascii_case(&sha512))
    {
        return Ok(None);
    }
    Ok(Some(json!({
        "path": entry.name,
        "hashes": {"sha1": sha1, "sha512": sha512},
        "downloads": [file.url],
        "fileSize": size,
    })))
}

impl Instances {
    /// Writes the instance `name` to the `.mrpack` file `output`, replacing it at once
    /// when the whole pack is written. Jars in `mods` that Modrinth knows are listed
    /// with their download address; everything else is stored in the pack. A disabled
    /// mod keeps its `.disabled` name. The stored copy of the game options leaves out
    /// the last server and the sound device. Needs the network if there are mods.
    pub async fn export_mrpack(
        &self,
        name: &str,
        output: &Path,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError> {
        let instance = self.get(name)?;
        let dependencies = dependencies(&instance)?;
        let walk = collect(&instance, &options.include)?;
        let output = musutils::fs::expand(output);
        let target = output.canonicalize().ok();

        let mut jars: Vec<(Entry, String)> = Vec::new();
        let mut stored = Vec::new();
        for (name, path) in walk.entries {
            // The pack being replaced is not a part of itself
            if target.is_some() && path.canonicalize().ok() == target {
                continue;
            }
            let entry = Entry { name, path };
            if is_jar(&entry.name) {
                let sha1 = sha1_file(&entry.path)?;
                jars.push((entry, sha1));
            } else {
                stored.push(entry);
            }
        }

        let mut known: HashMap<String, Version> = HashMap::new();
        let mut hashes: Vec<&str> = jars.iter().map(|(_, sha1)| sha1.as_str()).collect();
        hashes.sort_unstable();
        hashes.dedup();
        for batch in hashes.chunks(LOOKUP_BATCH) {
            known.extend(versions_from_hashes(batch).await?);
        }

        let mut files = Vec::new();
        for (entry, sha1) in jars {
            let file = match known.get(&sha1) {
                Some(version) => linked(&entry, &sha1, version)?,
                None => None,
            };
            match file {
                Some(file) => files.push(file),
                None => stored.push(entry),
            }
        }

        let version = options
            .version
            .clone()
            .or_else(|| {
                instance
                    .pack
                    .as_ref()
                    .map(|pack| pack.version.clone())
                    .filter(|v| !v.is_empty())
            })
            .unwrap_or_else(|| DEFAULT_VERSION.to_string());
        let manifest = json!({
            "formatVersion": 1,
            "game": "minecraft",
            "versionId": version,
            "name": instance.name,
            "files": files,
            "dependencies": dependencies,
        });

        let parent = match output.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        let size = |entry: &Entry| entry.path.metadata().map_or(0, |m| m.len());
        check_space(parent, stored.iter().map(size).sum()).map_err(io(parent))?;
        let mut builder = tempfile::Builder::new();
        builder.prefix(".rml-export-");
        // Temporary files are private by default, a pack is made to be shared
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o666));
        }
        let mut temp = builder.tempfile_in(parent).map_err(io(parent))?;
        let mut zip = zip::ZipWriter::new(temp.as_file_mut());
        zip.start_file("modrinth.index.json", SimpleFileOptions::default())?;
        zip.write_all(manifest.to_string().as_bytes())
            .map_err(io(&output))?;
        for entry in &stored {
            if is_options(&entry.name) {
                let text = std::fs::read(&entry.path).map_err(io(&entry.path))?;
                zip.start_file(
                    format!("overrides/{}", entry.name),
                    SimpleFileOptions::default(),
                )?;
                zip.write_all(&public_options(&text)).map_err(io(&output))?;
                continue;
            }
            let mut file = File::open(&entry.path).map_err(io(&entry.path))?;
            let size = file.metadata().map_err(io(&entry.path))?.len();
            let large = size >= u64::from(u32::MAX);
            zip.start_file(
                format!("overrides/{}", entry.name),
                SimpleFileOptions::default().large_file(large),
            )?;
            std::io::copy(&mut file, &mut zip).map_err(io(&entry.path))?;
        }
        zip.finish()?;
        temp.as_file().sync_all().map_err(io(&output))?;
        temp.persist(&output).map_err(|e| io(&output)(e.error))?;
        Ok(ExportReport {
            path: output,
            linked: manifest["files"].as_array().map_or(0, Vec::len),
            overrides: stored.len(),
            skipped: walk.skipped,
        })
    }
}
