use std::fmt;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::clean::size_of;
use super::error::InstanceError;
use super::name::validate_name;
use super::shortcut::folders;
use crate::core::disk::check_copy;
use crate::extra::profiles::{DEFAULT_INSTANCE_FILE, InstanceConfig};

const STAGING_PREFIX: &str = ".rml-tmp-";
const TRASH_PREFIX: &str = ".rml-del-";
const PACK_KEY: &str = "pack";

/// The modpack an instance was made from, stored under `pack` in `rml.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackInfo {
    pub name: String,
    #[serde(default)]
    pub version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loader {
    Fabric,
    Quilt,
    NeoForge,
    Forge,
}

impl Loader {
    pub const ALL: [Loader; 4] = [
        Loader::Fabric,
        Loader::Quilt,
        Loader::NeoForge,
        Loader::Forge,
    ];

    /// The name in commands, on Modrinth and of the setting in `rml.json`.
    pub fn id(&self) -> &'static str {
        match self {
            Loader::Fabric => "fabric",
            Loader::Quilt => "quilt",
            Loader::NeoForge => "neoforge",
            Loader::Forge => "forge",
        }
    }

    /// Whether this build can install it.
    pub(super) fn available(&self) -> bool {
        match self {
            Loader::Fabric => cfg!(feature = "fabric"),
            Loader::Quilt => cfg!(feature = "quilt"),
            Loader::NeoForge => cfg!(feature = "neoforge"),
            Loader::Forge => cfg!(feature = "forge"),
        }
    }

    /// The setting with its version.
    pub(super) fn of<'a>(&self, config: &'a InstanceConfig) -> &'a Option<String> {
        match self {
            Loader::Fabric => &config.fabric,
            Loader::Quilt => &config.quilt,
            Loader::NeoForge => &config.neoforge,
            Loader::Forge => &config.forge,
        }
    }

    pub(super) fn of_mut<'a>(&self, config: &'a mut InstanceConfig) -> &'a mut Option<String> {
        match self {
            Loader::Fabric => &mut config.fabric,
            Loader::Quilt => &mut config.quilt,
            Loader::NeoForge => &mut config.neoforge,
            Loader::Forge => &mut config.forge,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Loader::Fabric => "Fabric",
            Loader::Quilt => "Quilt",
            Loader::NeoForge => "NeoForge",
            Loader::Forge => "Forge",
        }
    }
}

impl fmt::Display for Loader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Instance {
    pub name: String,
    /// The game directory.
    pub dir: PathBuf,
    pub config: InstanceConfig,
    pub pack: Option<PackInfo>,
}

impl Instance {
    /// The configured loader and its version, which may be `latest`.
    pub fn loader(&self) -> Option<(Loader, &str)> {
        Loader::ALL
            .into_iter()
            .find_map(|loader| Some((loader, loader.of(&self.config).as_deref()?)))
    }
}

/// The instances of one directory.
#[derive(Debug, Clone)]
pub struct Instances {
    root: PathBuf,
}

/// A directory being built next to the instances; removed unless committed.
pub(super) struct Staging {
    dir: tempfile::TempDir,
    target: PathBuf,
    name: String,
}

impl Staging {
    pub(super) fn path(&self) -> &Path {
        self.dir.path()
    }

    /// Where the directory will be after [`Staging::commit`].
    pub(super) fn target(&self) -> &Path {
        &self.target
    }

    pub(super) fn commit(self) -> Result<(), InstanceError> {
        // Renaming onto an empty directory would silently replace it
        if self.target.symlink_metadata().is_ok() {
            return Err(InstanceError::AlreadyExists(self.name));
        }
        crate::core::rename::rename_dir(self.dir.path(), &self.target)
            .map_err(InstanceError::io(&self.target))?;
        // The path no longer exists: nothing left to remove
        let _ = self.dir.keep();
        Ok(())
    }
}

/// Some packs carry the game version in the name of a Forge release: `1.20.1-47.4.32`.
pub(crate) fn name_forge(minecraft: &str, loader: &mut String) {
    let version = loader.strip_prefix(&format!("{minecraft}-"));
    let version = version.unwrap_or(loader);
    *loader = version.split('-').next().unwrap_or(version).to_string();
}

/// The only loader of the settings with its version.
pub(super) fn one_loader(
    config: &InstanceConfig,
) -> Result<Option<(Loader, String)>, InstanceError> {
    let mut chosen = Loader::ALL
        .into_iter()
        .filter_map(|loader| Some((loader, loader.of(config).clone()?)));
    let first = chosen.next();
    if chosen.next().is_some() {
        return Err(InstanceError::InvalidSettings(
            "an instance has one mod loader: Fabric, Quilt, NeoForge or Forge".into(),
        ));
    }
    Ok(first)
}

fn check_settings(config: &InstanceConfig) -> Result<(), InstanceError> {
    let invalid = |msg: &str| Err(InstanceError::InvalidSettings(msg.to_string()));
    let Some(version) = &config.version_id else {
        return invalid("a Minecraft version is required");
    };
    let loaders = Loader::ALL.iter().filter_map(|l| l.of(config).as_ref());
    for id in std::iter::once(version).chain(loaders) {
        if !crate::core::safe_name(id) || id == ".." {
            return Err(InstanceError::InvalidSettings(format!(
                "invalid version identifier: {id:?}"
            )));
        }
    }
    one_loader(config)?;
    for (name, value) in [("JVM", &config.jvm_args), ("game", &config.game_args)] {
        if let Err(e) = crate::core::run::split_args(value.as_deref().unwrap_or("")) {
            return Err(InstanceError::InvalidSettings(format!(
                "invalid {name} arguments: {e}"
            )));
        }
    }
    Ok(())
}

/// Writes `rml.json`, keeping the keys it does not know.
pub(super) fn write_config(
    dir: &Path,
    config: &InstanceConfig,
    pack: Option<&PackInfo>,
) -> Result<(), InstanceError> {
    let path = dir.join(DEFAULT_INSTANCE_FILE);
    let json_error = |source| InstanceError::Json {
        path: path.clone(),
        source,
    };
    let mut object = config.merged_into(&path).map_err(json_error)?;
    if let Some(pack) = pack {
        object.insert(
            PACK_KEY.to_string(),
            serde_json::to_value(pack).map_err(json_error)?,
        );
    }
    let text = serde_json::to_string_pretty(&object).map_err(json_error)?;
    musutils::fs::write_atomic(&path, text).map_err(InstanceError::io(&path))
}

fn read_config(dir: &Path) -> Result<(InstanceConfig, Option<PackInfo>), InstanceError> {
    let path = dir.join(DEFAULT_INSTANCE_FILE);
    let json_error = |source| InstanceError::Json {
        path: path.clone(),
        source,
    };
    let text = std::fs::read_to_string(&path).map_err(InstanceError::io(&path))?;
    let value: Value = serde_json::from_str(&text).map_err(json_error)?;
    let pack = value
        .get(PACK_KEY)
        .and_then(|pack| PackInfo::deserialize(pack).ok());
    Ok((serde_json::from_value(value).map_err(json_error)?, pack))
}

// `.` and `..` are resolved by name only
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

/// Copies `from/rel` into `to/rel`. Links are copied as links; one that would not
/// lead to the matching place from `target` is rewritten. `alias` is another path of `from`.
pub(crate) fn copy_tree(
    from: &Path,
    alias: &Path,
    to: &Path,
    target: &Path,
    rel: &Path,
    skip: &dyn Fn(&Path) -> bool,
) -> Result<(), InstanceError> {
    let source = from.join(rel);
    for entry in std::fs::read_dir(&source).map_err(InstanceError::io(&source))? {
        let entry = entry.map_err(InstanceError::io(&source))?;
        let path = entry.path();
        let inner = rel.join(entry.file_name());
        if skip(&inner) {
            continue;
        }
        let copy = to.join(&inner);
        let kind = entry.file_type().map_err(InstanceError::io(&path))?;
        if kind.is_symlink() {
            let link = std::fs::read_link(&path).map_err(InstanceError::io(&path))?;
            let old = lexical(&from.join(rel).join(&link));
            let wanted = match old.strip_prefix(from).or_else(|_| old.strip_prefix(alias)) {
                Ok(inside) => target.join(inside),
                Err(_) => old.clone(),
            };
            let link = if lexical(&target.join(rel).join(&link)) == wanted {
                link
            } else {
                wanted
            };
            make_link(&link, &path, &copy).map_err(InstanceError::io(&copy))?;
        } else if kind.is_dir() {
            std::fs::create_dir(&copy).map_err(InstanceError::io(&copy))?;
            copy_tree(from, alias, to, target, &inner, skip)?;
        } else if kind.is_file() {
            std::fs::copy(&path, &copy).map_err(InstanceError::io(&path))?;
        }
        // Sockets and pipes are left out: reading them would block
    }
    Ok(())
}

#[cfg(unix)]
fn make_link(link: &Path, _source: &Path, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(link, at)
}

#[cfg(windows)]
fn make_link(link: &Path, source: &Path, at: &Path) -> std::io::Result<()> {
    if source.is_dir() {
        std::os::windows::fs::symlink_dir(link, at)
    } else {
        std::os::windows::fs::symlink_file(link, at)
    }
}

impl Instances {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self {
            root: musutils::fs::expand(root.into()),
        }
    }

    /// The directory from `instances_path` in `paths.json`.
    pub fn load() -> Result<Self, InstanceError> {
        Ok(Self::at(crate::core::config::get_instances_path()?))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where the instance `name` is or would be.
    pub fn dir(&self, name: &str) -> Result<PathBuf, InstanceError> {
        validate_name(name)?;
        Ok(self.root.join(name))
    }

    /// Sorted names of the directories that hold an `rml.json`.
    pub fn names(&self) -> Result<Vec<String>, InstanceError> {
        let entries = match std::fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(InstanceError::io(&self.root)(e)),
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(InstanceError::io(&self.root))?;
            if let Ok(name) = entry.file_name().into_string()
                && validate_name(&name).is_ok()
                && entry.path().join(DEFAULT_INSTANCE_FILE).is_file()
            {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn get(&self, name: &str) -> Result<Instance, InstanceError> {
        let dir = self.dir(name)?;
        if !dir.is_dir() {
            return Err(InstanceError::NotFound(name.to_string()));
        }
        if !dir.join(DEFAULT_INSTANCE_FILE).is_file() {
            return Err(InstanceError::NotAnInstance(dir));
        }
        let (config, pack) = read_config(&dir)?;
        Ok(Instance {
            name: name.to_string(),
            dir,
            config,
            pack,
        })
    }

    /// The instances set to the version `version_id`, sorted. Ones that cannot be
    /// read are left out.
    pub fn version_users(&self, version_id: &str) -> Result<Vec<String>, InstanceError> {
        let mut users = self.names()?;
        users.retain(|name| {
            self.get(name)
                .is_ok_and(|i| i.config.version_id.as_deref() == Some(version_id))
        });
        Ok(users)
    }

    /// Fails if an entry of the directory has this name in any case.
    pub(super) fn check_free(&self, name: &str) -> Result<(), InstanceError> {
        self.check_free_except(name, "")
    }

    /// [`check_free`](Self::check_free) that does not count the entry `own`.
    pub(super) fn check_free_except(&self, name: &str, own: &str) -> Result<(), InstanceError> {
        validate_name(name)?;
        let wanted = name.to_lowercase();
        let entries = match std::fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(InstanceError::io(&self.root)(e)),
        };
        for entry in entries {
            let entry = entry.map_err(InstanceError::io(&self.root))?;
            let existing = entry.file_name().to_string_lossy().into_owned();
            if existing.to_lowercase() == wanted && (existing != own || name == own) {
                return Err(InstanceError::AlreadyExists(existing));
            }
        }
        Ok(())
    }

    pub(super) fn staging(&self, name: &str) -> Result<Staging, InstanceError> {
        self.check_free(name)?;
        std::fs::create_dir_all(&self.root).map_err(InstanceError::io(&self.root))?;
        let mut builder = tempfile::Builder::new();
        builder.prefix(STAGING_PREFIX);
        // Temporary directories are private by default, an instance is an ordinary one
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o777));
        }
        let dir = builder
            .tempdir_in(&self.root)
            .map_err(InstanceError::io(&self.root))?;
        Ok(Staging {
            dir,
            target: self.root.join(name),
            name: name.to_string(),
        })
    }

    /// Creates the instance `name`. `game_path` is dropped: the instance is the game directory.
    pub fn create(&self, name: &str, config: &InstanceConfig) -> Result<Instance, InstanceError> {
        check_settings(config)?;
        let mut config = config.clone();
        config.game_path = None;
        let staging = self.staging(name)?;
        write_config(staging.path(), &config, None)?;
        staging.commit()?;
        self.get(name)
    }

    /// Stores changed settings of an existing instance.
    pub fn save(&self, instance: &Instance) -> Result<(), InstanceError> {
        check_settings(&instance.config)?;
        let dir = self.get(&instance.name)?.dir;
        write_config(&dir, &instance.config, instance.pack.as_ref())
    }

    /// Copies an instance with everything in it.
    pub fn clone_instance(&self, source: &str, name: &str) -> Result<Instance, InstanceError> {
        let source = self.get(source)?;
        let staging = self.staging(name)?;
        let from = source
            .dir
            .canonicalize()
            .map_err(InstanceError::io(&source.dir))?;
        let root = self
            .root
            .canonicalize()
            .map_err(InstanceError::io(&self.root))?;
        if root.starts_with(&from) {
            return Err(InstanceError::InvalidSettings(format!(
                "{} holds the instances directory and cannot be copied",
                source.dir.display()
            )));
        }
        check_copy(&from, staging.path(), size_of(&from))
            .map_err(InstanceError::io(staging.path()))?;
        copy_tree(
            &from,
            &source.dir,
            staging.path(),
            &root.join(name),
            Path::new(""),
            &|_| false,
        )?;

        let mut config = source.config.clone();
        config.game_path = None;
        // A relative one means the same place in the copy
        if let Some(spawn) = &config.spawn_path
            && (spawn.is_absolute() || spawn.starts_with("~"))
            && let Ok(inside) = musutils::fs::expand(spawn).strip_prefix(&source.dir)
        {
            config.spawn_path = Some(staging.target().join(inside));
        }
        // A linked rml.json would still be the source's file
        let file = staging.path().join(DEFAULT_INSTANCE_FILE);
        if file.is_symlink() {
            let bytes = std::fs::read(&file).map_err(InstanceError::io(&file))?;
            std::fs::remove_file(&file).map_err(InstanceError::io(&file))?;
            std::fs::write(&file, bytes).map_err(InstanceError::io(&file))?;
        }
        // The copy has not been played
        let played = staging.path().join(super::playtime::DIRECTORY);
        match std::fs::remove_dir_all(&played) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound && !played.is_symlink() => {
                return Err(InstanceError::io(&played)(e));
            }
            _ => {}
        }
        write_config(staging.path(), &config, source.pack.as_ref())?;
        staging.commit()?;
        self.get(name)
    }

    /// Removes an instance and everything in it. Links are removed, never followed;
    /// a directory without `rml.json` is refused, and so is an instance whose game runs.
    pub fn delete(&self, name: &str) -> Result<(), InstanceError> {
        let dir = self.dir(name)?;
        let metadata = dir
            .symlink_metadata()
            .map_err(|_| InstanceError::NotFound(name.to_string()))?;
        if !dir.join(DEFAULT_INSTANCE_FILE).is_file() {
            return Err(InstanceError::NotAnInstance(dir));
        }
        if super::playtime::running(&dir) {
            return Err(InstanceError::Running(name.to_string()));
        }
        if metadata.file_type().is_symlink() {
            // A link to a directory is removed with `remove_dir` on Windows
            std::fs::remove_file(&dir)
                .or_else(|_| std::fs::remove_dir(&dir))
                .map_err(InstanceError::io(&dir))?;
            super::shortcut::forget(&folders(), name, &dir);
            return Ok(());
        }
        // Renamed first, so that a failure part way leaves no half instance behind
        let trash = tempfile::Builder::new()
            .prefix(TRASH_PREFIX)
            .tempdir_in(&self.root)
            .map_err(InstanceError::io(&self.root))?;
        let doomed = trash.path().join("instance");
        crate::core::rename::rename_dir(&dir, &doomed).map_err(InstanceError::io(&dir))?;
        super::shortcut::forget(&folders(), name, &dir);
        std::fs::remove_dir_all(&doomed).map_err(InstanceError::io(&doomed))
    }
}
