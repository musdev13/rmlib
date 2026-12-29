use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::core::CoreChoice;
use super::error::ServerError;
use super::properties::Properties;
use super::state::{HostLock, STATE_DIR};
use crate::extra::dir_name::problem;
use crate::extra::resman::worlds::Worlds;

pub(super) const CONFIG_FILE: &str = "rml-server.json";
pub(super) const PROPERTIES_FILE: &str = "server.properties";
const EULA_FILE: &str = "eula.txt";
const STAGING_PREFIX: &str = ".rml-tmp-";
const TRASH_PREFIX: &str = ".rml-del-";
/// Every key of [`ServerConfig`]: other keys of `rml-server.json` are kept on save.
const CONFIG_KEYS: [&str; 8] = [
    "version_id",
    "ram",
    "java",
    "jvm_args",
    "auto_restart",
    "backup_before_start",
    "backup_every_hours",
    "backup_every_keep",
];

/// What `rml` knows about a server, `rml-server.json`. The rest is in `server.properties`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerConfig {
    pub version_id: String,
    /// `4G` or `512M`; a number alone means gigabytes. [`super::DEFAULT_RAM`] if absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram: Option<String>,
    /// A runtime name, a path or a command, as in the settings of an instance.
    /// The one Mojang names for the version if absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jvm_args: Option<String>,
    /// Start again after a crash, at most 3 times in 10 minutes.
    #[serde(default)]
    pub auto_restart: bool,
    /// Back up a changed world before a start and keep this many such backups.
    /// Off if absent. See [`Servers::backup_before_start`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_before_start: Option<u32>,
    /// Back up the world of the running server this often, 1 to 720 hours. Off if
    /// absent. Takes effect without a restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_every_hours: Option<u32>,
    /// How many of those backups are kept, 5 if absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_every_keep: Option<u32>,
}

impl ServerConfig {
    pub fn new(version_id: impl Into<String>) -> Self {
        Self {
            version_id: version_id.into(),
            ..Self::default()
        }
    }

    /// The value of `-Xmx`.
    pub(super) fn memory(&self) -> Result<String, ServerError> {
        let ram = self.ram.as_deref().unwrap_or(super::DEFAULT_RAM).trim();
        let (number, unit) = match ram.strip_suffix(|c: char| "kKmMgG".contains(c)) {
            Some(number) => (number, &ram[number.len()..]),
            None => (ram, "G"),
        };
        if number.bytes().all(|b| b.is_ascii_digit()) && number.parse::<u32>().is_ok_and(|n| n > 0)
        {
            Ok(format!("{number}{unit}"))
        } else {
            Err(ServerError::InvalidSettings(format!(
                "invalid memory size {ram:?}: expected a number like 4G or 512M"
            )))
        }
    }

    pub(super) fn arguments(&self) -> Result<Vec<String>, ServerError> {
        crate::core::run::split_args(self.jvm_args.as_deref().unwrap_or(""))
            .map_err(|e| ServerError::InvalidSettings(format!("invalid JVM arguments: {e}")))
    }

    /// What [`Servers::save`] checks too.
    pub fn check(&self) -> Result<(), ServerError> {
        let id = &self.version_id;
        if !crate::core::safe_name(id) || id == ".." {
            return Err(ServerError::InvalidSettings(format!(
                "invalid version identifier: {id:?}"
            )));
        }
        if self
            .backup_every_hours
            .is_some_and(|hours| !(1..=720).contains(&hours))
        {
            return Err(ServerError::InvalidSettings(
                "backups can be made every 1 to 720 hours".into(),
            ));
        }
        if self.backup_every_keep == Some(0) {
            return Err(ServerError::InvalidSettings(
                "at least one scheduled backup has to be kept".into(),
            ));
        }
        self.memory()?;
        self.arguments().map(drop)
    }
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Server {
    pub name: String,
    pub dir: PathBuf,
    pub config: ServerConfig,
}

impl Server {
    pub fn properties_file(&self) -> PathBuf {
        self.dir.join(PROPERTIES_FILE)
    }

    pub fn properties(&self) -> Result<Properties, ServerError> {
        Properties::read(&self.properties_file())
    }

    /// A running server reads them at its next start, and may write its own before.
    pub fn save_properties(&self, properties: &Properties) -> Result<(), ServerError> {
        properties.write(&self.properties_file())
    }

    pub fn eula_accepted(&self) -> Result<bool, ServerError> {
        let eula = Properties::read(&self.dir.join(EULA_FILE))?;
        Ok(eula
            .get("eula")
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("true")))
    }

    /// Only for a user who said that they accept the EULA at [`super::EULA_URL`].
    pub fn accept_eula(&self) -> Result<(), ServerError> {
        let path = self.dir.join(EULA_FILE);
        let mut eula = Properties::read(&path)?;
        eula.set("eula", "true");
        eula.write(&path)
    }

    /// `level-name` in `server.properties`.
    pub fn world_name(&self) -> Result<String, ServerError> {
        let properties = self.properties()?;
        let name = properties.get("level-name").filter(|name| !name.is_empty());
        Ok(name.unwrap_or("world").to_string())
    }

    /// The directory of the world.
    pub fn world(&self) -> Result<PathBuf, ServerError> {
        Ok(self.dir.join(self.world_name()?))
    }

    /// The world and its backups.
    pub fn worlds(&self) -> Worlds {
        Worlds::server(&self.dir)
    }

    /// The output of the last start; the one before is `rml-console.1.log`.
    pub fn console_log(&self) -> PathBuf {
        self.dir.join(super::console::LOG)
    }
}

/// All of `rml-server.json`, also the keys that are not in [`ServerConfig`].
pub(super) fn read_object(dir: &Path) -> Result<Map<String, Value>, ServerError> {
    let path = dir.join(CONFIG_FILE);
    let text = std::fs::read_to_string(&path).map_err(ServerError::io(&path))?;
    serde_json::from_str(&text).map_err(|source| ServerError::Json { path, source })
}

pub(super) fn write_object(dir: &Path, object: &Map<String, Value>) -> Result<(), ServerError> {
    let path = dir.join(CONFIG_FILE);
    let text = serde_json::to_string_pretty(object).map_err(|source| ServerError::Json {
        path: path.clone(),
        source,
    })?;
    musutils::fs::write_atomic(&path, text).map_err(ServerError::io(&path))
}

/// Writes `rml-server.json`, keeping the keys it does not know.
fn write_config(dir: &Path, config: &ServerConfig) -> Result<(), ServerError> {
    let mut object: Map<String, Value> = std::fs::read(dir.join(CONFIG_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    set_config(&mut object, config).map_err(|source| ServerError::Json {
        path: dir.join(CONFIG_FILE),
        source,
    })?;
    write_object(dir, &object)
}

fn set_config(object: &mut Map<String, Value>, config: &ServerConfig) -> serde_json::Result<()> {
    for key in CONFIG_KEYS {
        object.remove(key);
    }
    if let Value::Object(fields) = serde_json::to_value(config)? {
        object.extend(fields);
    }
    Ok(())
}

/// Stores the settings and the core together.
pub(super) fn write_choice(
    dir: &Path,
    config: &ServerConfig,
    choice: &CoreChoice,
) -> Result<(), ServerError> {
    let mut object = read_object(dir)?;
    set_config(&mut object, config).map_err(|source| ServerError::Json {
        path: dir.join(CONFIG_FILE),
        source,
    })?;
    choice.store(&mut object);
    write_object(dir, &object)
}

/// Writes the first `rml-server.json` of a directory, all at once.
pub(super) fn write_new(
    dir: &Path,
    config: &ServerConfig,
    choice: &CoreChoice,
) -> Result<(), ServerError> {
    let mut object = Map::new();
    set_config(&mut object, config).map_err(|source| ServerError::Json {
        path: dir.join(CONFIG_FILE),
        source,
    })?;
    choice.store(&mut object);
    write_object(dir, &object)
}

/// The servers of one directory.
#[derive(Debug, Clone)]
pub struct Servers {
    root: PathBuf,
}

impl Servers {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self {
            root: musutils::fs::expand(root.into()),
        }
    }

    /// The directory from `servers_path` in `paths.json`.
    pub fn load() -> Result<Self, ServerError> {
        Ok(Self::at(crate::core::config::get_servers_path()?))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where the server `name` is or would be.
    pub fn dir(&self, name: &str) -> Result<PathBuf, ServerError> {
        match problem(name) {
            None => Ok(self.root.join(name)),
            Some(reason) => Err(ServerError::InvalidName {
                name: name.to_string(),
                reason,
            }),
        }
    }

    fn entries(&self) -> Result<Vec<String>, ServerError> {
        let entries = match std::fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(ServerError::io(&self.root)(e)),
        };
        entries
            .map(|entry| {
                let entry = entry.map_err(ServerError::io(&self.root))?;
                Ok(entry.file_name().to_string_lossy().into_owned())
            })
            .collect()
    }

    /// Sorted names of the directories that hold an `rml-server.json`.
    pub fn names(&self) -> Result<Vec<String>, ServerError> {
        let mut names = self.entries()?;
        names.retain(|name| {
            problem(name).is_none() && self.root.join(name).join(CONFIG_FILE).is_file()
        });
        names.sort();
        Ok(names)
    }

    pub fn get(&self, name: &str) -> Result<Server, ServerError> {
        let dir = self.dir(name)?;
        if !dir.is_dir() {
            return Err(ServerError::NotFound(name.to_string()));
        }
        let path = dir.join(CONFIG_FILE);
        if !path.is_file() {
            return Err(ServerError::NotAServer(dir));
        }
        let bytes = std::fs::read(&path).map_err(ServerError::io(&path))?;
        let config =
            serde_json::from_slice(&bytes).map_err(|source| ServerError::Json { path, source })?;
        Ok(Server {
            name: name.to_string(),
            dir,
            config,
        })
    }

    /// Creates the server `name`; [`Servers::install`] then gets its files. Start with
    /// [`Properties::new_server`] for a server that only this computer can join.
    pub fn create(
        &self,
        name: &str,
        config: &ServerConfig,
        properties: &Properties,
    ) -> Result<Server, ServerError> {
        self.create_with_core(name, config, properties, &CoreChoice::default())
    }

    /// [`Servers::create`] with a core for mods or plugins. Whether the core has the
    /// build and supports the version is only found out by [`Servers::install`]; ask
    /// [`super::core_builds`] before.
    pub fn create_with_core(
        &self,
        name: &str,
        config: &ServerConfig,
        properties: &Properties,
        core: &CoreChoice,
    ) -> Result<Server, ServerError> {
        config.check()?;
        core.check()?;
        properties.port()?;
        self.check_free(name)?;
        let staging = self.staging()?;
        write_config(staging.path(), config)?;
        write_choice(staging.path(), config, core)?;
        properties.write(&staging.path().join(PROPERTIES_FILE))?;
        self.commit(staging, name)
    }

    /// That `name` is valid and no other server or file has it.
    pub(super) fn check_free(&self, name: &str) -> Result<(), ServerError> {
        self.dir(name)?;
        let wanted = name.to_lowercase();
        match self
            .entries()?
            .into_iter()
            .find(|entry| entry.to_lowercase() == wanted)
        {
            Some(existing) => Err(ServerError::AlreadyExists(existing)),
            None => Ok(()),
        }
    }

    /// Where a new server is put together, out of the way until [`Servers::commit`].
    pub(super) fn staging(&self) -> Result<tempfile::TempDir, ServerError> {
        std::fs::create_dir_all(&self.root).map_err(ServerError::io(&self.root))?;
        let mut builder = tempfile::Builder::new();
        builder.prefix(STAGING_PREFIX);
        // Temporary directories are private by default, a server is an ordinary one
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o777));
        }
        builder
            .tempdir_in(&self.root)
            .map_err(ServerError::io(&self.root))
    }

    pub(super) fn commit(
        &self,
        staging: tempfile::TempDir,
        name: &str,
    ) -> Result<Server, ServerError> {
        let target = self.dir(name)?;
        // Renaming onto an empty directory would silently replace it
        if target.symlink_metadata().is_ok() {
            return Err(ServerError::AlreadyExists(name.to_string()));
        }
        crate::core::rename::rename_dir(staging.path(), &target)
            .map_err(ServerError::io(&target))?;
        // The path no longer exists: nothing left to remove
        let _ = staging.keep();
        self.get(name)
    }

    /// Stores changed settings of an existing server. A running one uses them from
    /// its next start.
    pub fn save(&self, server: &Server) -> Result<(), ServerError> {
        server.config.check()?;
        let dir = self.get(&server.name)?.dir;
        write_config(&dir, &server.config)
    }

    /// Removes a server and everything in it, its worlds included. A running one
    /// is refused, and so is a directory without `rml-server.json`.
    pub fn delete(&self, name: &str) -> Result<(), ServerError> {
        let dir = self.dir(name)?;
        let metadata = dir
            .symlink_metadata()
            .map_err(|_| ServerError::NotFound(name.to_string()))?;
        if !dir.join(CONFIG_FILE).is_file() {
            return Err(ServerError::NotAServer(dir));
        }
        if let Ok(server) = self.get(name) {
            self.check_no_host(&server)?;
        }
        // Held until the directory is gone, so that nothing starts meanwhile
        let lock = HostLock::try_take(&dir)?
            .ok_or_else(|| ServerError::AlreadyRunning(name.to_string()))?;
        super::state::check_orphan(name, &dir)?;
        if metadata.file_type().is_symlink() {
            // Windows does not remove what is open
            drop(lock);
            // A link to a directory is removed with `remove_dir` on Windows
            return std::fs::remove_file(&dir)
                .or_else(|_| std::fs::remove_dir(&dir))
                .map_err(ServerError::io(&dir));
        }
        // Renamed first, so that a failure part way leaves no half server behind
        let trash = tempfile::Builder::new()
            .prefix(TRASH_PREFIX)
            .tempdir_in(&self.root)
            .map_err(ServerError::io(&self.root))?;
        let doomed = trash.path().join("server");
        let lock = cfg!(unix).then_some(lock);
        crate::core::rename::rename_dir(&dir, &doomed).map_err(ServerError::io(&dir))?;
        drop(lock);
        std::fs::remove_dir_all(&doomed).map_err(ServerError::io(&doomed))
    }
}

impl Server {
    pub(super) fn state_file(&self, name: &str) -> PathBuf {
        self.dir.join(STATE_DIR).join(name)
    }
}

#[cfg(test)]
mod tests {
    use super::super::ServerCore;
    use super::*;

    #[test]
    fn unknown_keys_are_kept_and_names_checked() {
        let temp = tempfile::tempdir().unwrap();
        let servers = Servers::at(temp.path().join("servers"));
        assert!(servers.names().unwrap().is_empty());
        let config = ServerConfig::new("1.21.1");
        let properties = Properties::new_server();
        let mut server = servers.create("my", &config, &properties).unwrap();
        assert_eq!(server.config, config);
        assert_eq!(server.world().unwrap(), server.dir.join("world"));
        assert!(!server.eula_accepted().unwrap());

        let file = server.dir.join(CONFIG_FILE);
        std::fs::write(
            &file,
            r#"{"version_id":"1.21.1","ram":"2G","core":"paper","core_version":"133","later":[1]}"#,
        )
        .unwrap();
        server.config.ram = None;
        server.config.auto_restart = true;
        servers.save(&server).unwrap();
        let stored: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(
            stored,
            serde_json::json!({"version_id": "1.21.1", "core": "paper", "core_version": "133",
                "later": [1], "auto_restart": true})
        );
        assert_eq!(
            servers.core("my").unwrap(),
            CoreChoice::new(ServerCore::Paper, Some("133"))
        );

        for (name, taken) in [("MY", true), ("../x", false), (".x", false), ("", false)] {
            let error = servers.create(name, &config, &properties).unwrap_err();
            assert_eq!(matches!(error, ServerError::AlreadyExists(_)), taken);
        }
        std::fs::create_dir(temp.path().join("servers/other")).unwrap();
        assert!(matches!(
            servers.delete("other"),
            Err(ServerError::NotAServer(_))
        ));
        assert_eq!(servers.names().unwrap(), ["my"]);

        let lock = HostLock::try_take(&server.dir).unwrap().unwrap();
        assert!(matches!(
            servers.delete("my"),
            Err(ServerError::AlreadyRunning(_))
        ));
        drop(lock);
        servers.delete("my").unwrap();
        assert!(matches!(servers.get("my"), Err(ServerError::NotFound(_))));
        assert_eq!(std::fs::read_dir(servers.root()).unwrap().count(), 1);
    }

    #[test]
    fn settings_are_checked() {
        let with = |change: fn(&mut ServerConfig)| {
            let mut config = ServerConfig::new("1.21.1");
            change(&mut config);
            config
        };
        for (ram, memory) in [("4", "4G"), ("4G", "4G"), ("512m", "512m")] {
            let mut config = ServerConfig::new("1");
            config.ram = Some(ram.into());
            assert_eq!(config.memory().unwrap(), memory);
        }
        for bad in [
            with(|c| c.version_id = "../x".into()),
            with(|c| c.version_id.clear()),
            with(|c| c.ram = Some("lots".into())),
            with(|c| c.ram = Some("0G".into())),
            with(|c| c.ram = Some("".into())),
            with(|c| c.ram = Some("4G -javaagent:x".into())),
            with(|c| c.jvm_args = Some("\"open".into())),
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }
}
