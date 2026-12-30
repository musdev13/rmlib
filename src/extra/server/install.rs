//! The files a server needs: `server.jar` from Mojang or those of its core, and Java.
//! New ones are gathered in a directory beside the old ones and take their place when
//! all are there; whatever fails, the server stays as it was.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::core::net::{RemoteFile, Sources, Stage, Sums, sha1};
use super::core::{self, CoreBuild, CoreChoice, Launch, ServerCore};
use super::custom::check_jar;
use super::error::ServerError;
use super::state::{STATE_DIR, read_json, write_json};
use super::store::{Server, Servers};
use crate::core::config::Paths;
use crate::core::java::{JavaRequirement, required_java};
use crate::core::log4j::{FILTERING, LITERAL, LogConfig, NO_LOOKUPS};
use crate::core::version::install::InstallEvent;
use crate::extra::instances::{PlayEvent, Shared, chosen_java};

pub(super) const JAR: &str = "server.jar";
const INSTALLED: &str = "installed.json";
/// In the directory of the background process, which is not that of the server.
const LOG_CONFIG: &str = "log4j2.xml";
/// On Windows Java uses the code page of the system. Up to 17 only the first one counts.
const UTF8_CONSOLE: [&str; 4] = [
    "-Dfile.encoding=UTF-8",
    "-Dstdin.encoding=UTF-8",
    "-Dstdout.encoding=UTF-8",
    "-Dstderr.encoding=UTF-8",
];

pub(super) type Events<'a> = &'a (dyn Fn(ServerEvent) + Send + Sync);

#[derive(Debug)]
#[non_exhaustive]
pub enum ServerEvent {
    DownloadingServer {
        version: String,
        bytes: Option<u64>,
    },
    InstallingJava {
        major: u32,
    },
    /// Stage and progress of installing Java.
    Install(InstallEvent),
    /// Which build of the core is going to be installed. One that is not `stable` was
    /// asked for, or there is no other.
    ChosenBuild {
        core: ServerCore,
        build: String,
        stable: bool,
    },
    DownloadingLibraries {
        count: usize,
    },
    /// [`super::Servers::create_from_instance`] asks which mods run on a server.
    CheckingMods {
        count: usize,
    },
    /// [`super::Servers::create_from_instance`] copies the world.
    CopyingWorld,
    /// Takes up to some minutes, and downloads by itself.
    RunningInstaller {
        core: ServerCore,
    },
}

/// Which files are there, so that they are not downloaded again. Older versions of
/// rml wrote only what belongs to `server.jar`.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Installed {
    pub version: String,
    /// Of `server.jar`; empty for a core that has none.
    sha1: String,
    java_component: String,
    java_major: u32,
    /// Whether it needs [`LOG_CONFIG`].
    #[serde(default)]
    log_config: bool,
    /// When the version came out, as Mojang writes it.
    #[serde(default)]
    pub release_time: String,
    #[serde(default)]
    pub core: ServerCore,
    /// Stays until another one is asked for.
    #[serde(default)]
    pub build: Option<String>,
    #[serde(default = "yes")]
    pub stable: bool,
    #[serde(default)]
    launch: Launch,
    /// The other files of the core.
    #[serde(default)]
    files: Vec<InstalledFile>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Serialize, Deserialize)]
struct InstalledFile {
    path: String,
    sha1: String,
}

/// What Mojang gives servers of 1.7 to 1.16.5 against Log4Shell, with which a chat
/// message could run a program. Later versions have a property for it, see
/// [`Server::command`], or are not affected.
fn log_config(release_time: &str) -> Option<&'static LogConfig> {
    // The dates begin with the year, so they are in the order of their text. The
    // first is before the first version with Log4j, the second of a newer Log4j
    if !("2013-09-01".."2021-06-08").contains(&release_time) {
        None
    } else if release_time < "2017-04-12" {
        Some(&FILTERING)
    } else {
        Some(&LITERAL)
    }
}

/// Whether the log configuration of a Bukkit core can stay. The build date tells
/// nothing before 1.8: Paper's only one for 1.7.10, of 2025, is open to Log4Shell.
fn own_log_config(release_time: &str, built: &str) -> bool {
    release_time >= "2014-09-01" && core::has_fixed_log4j(built)
}

impl Installed {
    pub fn read(server: &Server) -> Option<Self> {
        read_json(&server.state_file(INSTALLED))
    }

    /// The part of the version description that names its Java.
    fn java(&self) -> Value {
        json!({"javaVersion": {
            "component": self.java_component,
            "majorVersion": self.java_major,
        }})
    }

    /// Whether it is what the settings ask for.
    pub fn is(&self, version: &str, choice: &CoreChoice) -> bool {
        self.version == version
            && self.core == choice.core
            && (choice.build.is_none() || choice.build == self.build)
            && self.own_jar() == choice.jar.as_deref()
    }

    /// The jar of a custom server.
    fn own_jar(&self) -> Option<&str> {
        match &self.launch {
            Launch::Own(jar) => Some(jar),
            _ => None,
        }
    }

    /// `server.jar` and the other files, with their hashes.
    fn all_files(&self) -> Vec<(String, String)> {
        let others = self.files.iter().filter(|file| {
            // Read from a file that others can write
            crate::core::safe_relative(&file.path)
        });
        let jar = (!self.sha1.is_empty()).then(|| (JAR.to_string(), self.sha1.clone()));
        jar.into_iter()
            .chain(others.map(|file| (file.path.clone(), file.sha1.clone())))
            .collect()
    }

    /// Whether all files are there and as they were downloaded.
    async fn is_whole(&self, server: &Server) -> bool {
        if self.log_config && !server.state_file(LOG_CONFIG).is_file() {
            return false;
        }
        // Whatever is in it: the user may replace it
        if let Some(jar) = self.own_jar()
            && !server.dir.join(jar).is_file()
        {
            return false;
        }
        for (file, sha1) in self.all_files() {
            if !crate::core::version::install::cached(&server.dir.join(file), Some(&sha1)).await {
                return false;
            }
        }
        true
    }
}

/// Where everything is and comes from.
pub(super) struct Context {
    pub shared: Shared,
    pub sources: Sources,
}

impl Context {
    pub fn load() -> Result<Self, ServerError> {
        Ok(Self {
            shared: shared()?,
            sources: Sources::default(),
        })
    }
}

/// The directories where servers and instances find the same Java.
fn shared() -> Result<Shared, ServerError> {
    let paths = Paths::load()?;
    Ok(Shared {
        versions: paths.versions_pathbuf(),
        assets: paths.assets_pathbuf(),
        libs: paths.libs_pathbuf(),
        runtime: paths.runtime_pathbuf(),
        offline: false,
    })
}

/// The Java of the settings, if they name one.
fn own_java(server: &Server, runtime: &Path) -> Result<Option<PathBuf>, ServerError> {
    let Some(java) = &server.config.java else {
        return Ok(None);
    };
    let path = chosen_java(java, runtime)?;
    if path.components().count() > 1 && !path.is_file() {
        return Err(ServerError::Java(format!(
            "{} does not exist",
            path.display()
        )));
    }
    Ok(Some(path))
}

/// The description of a version: the installed one, else that of Mojang.
pub(super) async fn description(versions: &Path, id: &str) -> Result<Value, ServerError> {
    let installed = versions.join(id).join(format!("{id}.json"));
    if let Some(json) = read_json::<Value>(&installed)
        && json["id"] == id
    {
        return Ok(json);
    }
    let text = crate::core::version::get_version_json(id.to_string())
        .await
        .map_err(ServerError::Version)?;
    serde_json::from_str(&text).map_err(|e| ServerError::Version(e.into()))
}

/// Downloaded and checked, not yet in place.
pub(super) struct Staged {
    pub installed: Installed,
    stage: Stage,
}

/// Files that took the place of others, which are kept until all is done.
struct Swap<'a> {
    server: &'a Path,
    stage: &'a Stage,
    /// The files, and whether there was one before.
    done: Vec<(String, bool)>,
}

impl Swap<'_> {
    fn old(&self, file: &str) -> PathBuf {
        self.stage.path(".old").join(file)
    }

    fn place(&mut self, file: &str) -> std::io::Result<()> {
        let (target, old) = (self.server.join(file), self.old(file));
        for path in [&target, &old] {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
        }
        let there = target.symlink_metadata().is_ok();
        if there {
            std::fs::rename(&target, &old)?;
        }
        if let Err(e) = std::fs::rename(self.stage.path(file), &target) {
            if there && std::fs::rename(&old, &target).is_err() {
                // For `undo` to try again, and to tell
                self.done.push((file.to_string(), there));
            }
            return Err(e);
        }
        self.done.push((file.to_string(), there));
        Ok(())
    }

    /// Tries all, and returns the first failure.
    fn undo(self) -> std::io::Result<()> {
        let mut result = Ok(());
        for (file, there) in self.done.iter().rev() {
            let target = self.server.join(file);
            let undone = match there {
                true => std::fs::rename(self.old(file), &target),
                false => std::fs::remove_file(&target),
            };
            result = result.and(undone);
        }
        result
    }
}

impl Staged {
    /// Puts all files in their places and then does the rest, or changes nothing.
    pub fn commit(
        self,
        server: &Server,
        rest: impl FnOnce() -> Result<(), ServerError>,
    ) -> Result<(), ServerError> {
        let before = Installed::read(server);
        let record = format!("{STATE_DIR}/{INSTALLED}");
        let path = self.stage.path(&record);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(ServerError::io(dir))?;
        }
        write_json(&path, &self.installed).map_err(ServerError::io(&path))?;

        let mut swap = Swap {
            server: &server.dir,
            stage: &self.stage,
            done: Vec::new(),
        };
        let mut result = Ok(());
        // The record is the last: without it the files count as not installed
        for file in self.stage.files.iter().chain([&record]) {
            // One that is in its place already is not in the stage
            if self.stage.path(file).is_file()
                && let Err(e) = swap.place(file)
            {
                result = Err(ServerError::io(&server.dir.join(file))(e));
                break;
            }
        }
        if let Err(e) = result.and_then(|()| rest()) {
            let Err(failed) = swap.undo() else {
                return Err(e);
            };
            // Dropped it would take the only copy of the old files with it
            let kept = self.stage.keep().join(".old");
            let text = format!("{e}; putting the old files back failed ({failed}), they are here");
            return Err(ServerError::io(&kept)(std::io::Error::other(text)));
        }
        if let Some(before) = before {
            remove_unused(server, &before, &self.installed);
        }
        Ok(())
    }
}

/// Removes the files of the core that was there before, unless somebody changed them.
fn remove_unused(server: &Server, before: &Installed, now: &Installed) {
    // The JAR of old Forge needs the files beside it
    if let (Launch::File(jar), Some(own)) = (&before.launch, now.own_jar())
        && jar.eq_ignore_ascii_case(own)
    {
        return;
    }
    let used = now.all_files();
    for (file, hash) in before.all_files() {
        let path = server.dir.join(&file);
        // It may be the one of rmlib that the user has made their own
        let own = now.own_jar();
        if !own.is_some_and(|jar| jar.eq_ignore_ascii_case(&file))
            && !used.iter().any(|(other, _)| *other == file)
            && sha1(&path) == Some(hash)
        {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// What to install.
pub(super) struct Wanted<'a> {
    pub version: &'a str,
    pub core: ServerCore,
    /// `None` for the default one.
    pub build: Option<&'a str>,
    /// That of a custom server.
    pub jar: Option<&'a str>,
}

/// Refuses to install over a `server.jar` of a custom server, which is the user's.
pub(super) fn keep_own_jar(server: &Server, core: ServerCore) -> Result<(), ServerError> {
    let custom = server
        .core()
        .is_ok_and(|choice| choice.core == ServerCore::Custom)
        || Installed::read(server).is_some_and(|known| known.core == ServerCore::Custom);
    let path = server.dir.join(JAR);
    if core != ServerCore::Custom && custom && path.symlink_metadata().is_ok() {
        return Err(would_replace(&path, core));
    }
    Ok(())
}

fn would_replace(path: &Path, core: ServerCore) -> ServerError {
    ServerError::InvalidSettings(format!(
        "{} is yours and {} would replace it: rename it or move it away first",
        path.display(),
        core.title()
    ))
}

/// [`keep_own_jar`] for old Forge, whose JARs have other names.
fn keep_other_jar(server: &Server, stage: &Stage, core: ServerCore) -> Result<(), ServerError> {
    let known = Installed::read(server);
    let known = known.as_ref().and_then(Installed::own_jar);
    let chosen = server.core().ok().and_then(|choice| choice.jar);
    for own in chosen.as_deref().into_iter().chain(known) {
        let path = server.dir.join(own);
        let new = stage.files.iter().find(|f| f.eq_ignore_ascii_case(own));
        if let Some(new) = new.and_then(|file| sha1(&stage.path(file)))
            && sha1(&path).is_some_and(|old| old != new)
        {
            return Err(would_replace(&path, core));
        }
    }
    Ok(())
}

/// Downloads all that `wanted` needs, and installs its Java.
pub(super) async fn prepare(
    context: &Context,
    server: &Server,
    wanted: &Wanted<'_>,
    events: Events<'_>,
) -> Result<Staged, ServerError> {
    let Wanted { version, core, .. } = *wanted;
    let shared = &context.shared;
    // Before anything is downloaded
    keep_own_jar(server, core)?;
    let own_jar = match core {
        ServerCore::Custom => {
            let jar = CoreChoice::custom(wanted.jar.unwrap_or_default());
            jar.check()?;
            let jar = jar.jar.unwrap_or_default();
            check_jar(&server.dir, &jar)?;
            Some(jar)
        }
        _ => None,
    };
    let own = own_java(server, &shared.runtime)?;
    let json = description(&shared.versions, version).await?;
    let game = match core {
        ServerCore::Custom => None,
        _ => {
            let file = &json["downloads"]["server"];
            let (Some(url), Some(hash)) = (file["url"].as_str(), file["sha1"].as_str()) else {
                return Err(ServerError::NoServerFile(version.to_string()));
            };
            Some(RemoteFile {
                url: url.to_string(),
                sums: Sums {
                    sha1: Some(hash.to_string()),
                    ..Sums::default()
                },
                size: file["size"].as_u64(),
            })
        }
    };
    let resolved = match core {
        ServerCore::Vanilla | ServerCore::Custom => None,
        _ => Some(core::resolve(&context.sources, core, version, wanted.build).await?),
    };
    if let Some(resolved) = &resolved {
        events(ServerEvent::ChosenBuild {
            core,
            build: resolved.build.id.clone(),
            stable: resolved.build.stable,
        });
    }
    let JavaRequirement { component, major } = required_java(&json);
    let release_time = json["releaseTime"].as_str().unwrap_or_default().to_string();
    let mut installed = Installed {
        version: version.to_string(),
        sha1: String::new(),
        java_component: component,
        java_major: major,
        log_config: false,
        release_time,
        core,
        build: resolved.as_ref().map(|r| r.build.id.clone()),
        stable: resolved.as_ref().is_none_or(|r| r.build.stable),
        launch: Launch::Jar,
        files: Vec::new(),
    };
    // The installers of NeoForge and Forge need it
    if own.is_none() && core != ServerCore::Vanilla {
        install_java(shared, &installed, events).await?;
    }

    let mut stage = Stage::new(&server.dir).map_err(ServerError::io(&server.dir))?;
    match (game, &resolved) {
        // Nothing to get: the jar is there
        (None, _) => installed.launch = Launch::Own(own_jar.unwrap_or_default()),
        (Some(game), None) => {
            events(ServerEvent::DownloadingServer {
                version: version.to_string(),
                bytes: game.size,
            });
            let fetched = stage.fetch(&game, JAR).await;
            fetched.map_err(ServerError::Download)?;
        }
        (Some(game), Some(resolved)) => {
            let java = own.clone();
            let java = java.unwrap_or_else(|| shared.installed_java(&installed.java()));
            let order = core::Order {
                sources: &context.sources,
                core,
                version,
                resolved,
                game,
                java: &java,
            };
            installed.launch = core::stage(&order, &mut stage, events).await?;
            keep_other_jar(server, &stage, core)?;
        }
    }
    for file in &stage.files {
        let staged = stage.path(file);
        let path = match staged.is_file() {
            true => staged,
            false => server.dir.join(file),
        };
        let sha1 = sha1(&path).ok_or_else(|| {
            ServerError::Download(format!("{} is gone after its download", path.display()))
        })?;
        if file == JAR {
            installed.sha1 = sha1;
        } else {
            let path = file.clone();
            installed.files.push(InstalledFile { path, sha1 });
        }
    }

    let built = resolved.as_ref().map_or("", |r| r.built.as_str());
    let own_config = core.is_bukkit() && own_log_config(&installed.release_time, built);
    if let Some(config) = log_config(&installed.release_time).filter(|_| !own_config) {
        let file = RemoteFile {
            url: config.url.to_string(),
            sums: Sums {
                sha1: Some(config.sha1.to_string()),
                ..Sums::default()
            },
            size: None,
        };
        let fetched = stage
            .fetch(&file, &format!("{STATE_DIR}/{LOG_CONFIG}"))
            .await;
        fetched.map_err(ServerError::Download)?;
        installed.log_config = true;
    }
    if own.is_none() && core == ServerCore::Vanilla {
        install_java(shared, &installed, events).await?;
    }
    Ok(Staged { installed, stage })
}

async fn install_java(
    shared: &Shared,
    installed: &Installed,
    on_event: Events<'_>,
) -> Result<(), ServerError> {
    // `clean` must not remove what is being installed
    let _lock = crate::core::dir_lock::shared(&[&shared.runtime]).await;
    shared
        .java(&installed.java(), &|event| match event {
            PlayEvent::InstallingJava { major } => {
                on_event(ServerEvent::InstallingJava { major });
            }
            PlayEvent::Install(event) => on_event(ServerEvent::Install(event)),
            _ => {}
        })
        .await?;
    Ok(())
}

/// When `version` came out; empty if nothing tells.
pub(super) async fn release_time(
    context: &Context,
    server: &Server,
    version: &str,
) -> Result<String, ServerError> {
    if let Some(known) = Installed::read(server)
        && known.version == version
        && !known.release_time.is_empty()
    {
        return Ok(known.release_time);
    }
    let json = description(&context.shared.versions, version).await?;
    Ok(json["releaseTime"].as_str().unwrap_or_default().to_string())
}

/// Whether `version` is older than that of the server.
pub(super) async fn is_downgrade(
    context: &Context,
    server: &Server,
    version: &str,
) -> Result<bool, ServerError> {
    let current = &server.config.version_id;
    if current == version {
        return Ok(false);
    }
    let new = release_time(context, server, version).await?;
    let old = release_time(context, server, current).await?;
    // Both begin with the date and have the same form
    Ok(new.is_empty() || old.is_empty() || new < old)
}

/// Whether there is nothing to download for these settings.
pub(super) async fn is_installed(server: &Server, version: &str, choice: &CoreChoice) -> bool {
    match Installed::read(server) {
        Some(known) => known.is(version, choice) && known.is_whole(server).await,
        None => false,
    }
}

/// The core that is installed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct InstalledCore {
    pub core: ServerCore,
    /// The Minecraft version.
    pub version: String,
    /// `None` for vanilla and custom.
    pub build: Option<CoreBuild>,
}

impl Servers {
    /// Gets the files of the chosen version and core and Java, if they are not there.
    /// Needs no network when they are. The build that is installed stays, also when a
    /// newer one comes out: see [`Servers::change`].
    pub async fn install(
        &self,
        name: &str,
        on_event: impl Fn(ServerEvent) + Send + Sync,
    ) -> Result<(), ServerError> {
        self.install_from(&Context::load()?, name, &on_event).await
    }

    pub(super) async fn install_from(
        &self,
        context: &Context,
        name: &str,
        events: Events<'_>,
    ) -> Result<(), ServerError> {
        let server = self.get(name)?;
        let choice = server.core()?;
        let version = &server.config.version_id;
        let own = own_java(&server, &context.shared.runtime)?;
        let known = Installed::read(&server).filter(|known| known.is(version, &choice));
        if let Some(known) = &known
            && known.is_whole(&server).await
        {
            if own.is_none() {
                install_java(&context.shared, known, events).await?;
            }
            return Ok(());
        }
        // A damaged file does not bring another build
        let known = known.and_then(|known| known.build);
        let wanted = Wanted {
            version,
            core: choice.core,
            build: choice.build.as_deref().or(known.as_deref()),
            jar: choice.jar.as_deref(),
        };
        let staged = prepare(context, &server, &wanted, events).await?;
        staged.commit(&server, || Ok(()))
    }

    /// What is installed, which need not be what the settings ask for. `None` before
    /// the first [`Servers::install`].
    pub fn installed_core(&self, name: &str) -> Result<Option<InstalledCore>, ServerError> {
        let known = Installed::read(&self.get(name)?);
        Ok(known.map(|known| InstalledCore {
            core: known.core,
            build: known.build.map(|id| CoreBuild {
                id,
                stable: known.stable,
            }),
            version: known.version,
        }))
    }

    /// Whether `version` is older than that of the server, going by when they came
    /// out. Also true if nothing tells.
    pub async fn is_downgrade(&self, name: &str, version: &str) -> Result<bool, ServerError> {
        is_downgrade(&Context::load()?, &self.get(name)?, version).await
    }
}

impl Server {
    /// When the installed version came out, if known.
    pub(super) fn installed_release_time(&self) -> Option<String> {
        Installed::read(self)
            .filter(|known| known.version == self.config.version_id)
            .map(|known| known.release_time)
            .filter(|time| !time.is_empty())
    }

    /// The build that is installed, if it is one of the chosen core.
    pub(super) fn installed_build(&self, choice: &CoreChoice) -> Option<String> {
        Installed::read(self)
            .filter(|known| known.is(&self.config.version_id, choice))?
            .build
    }

    /// What starts it, from the files that are there.
    pub(super) fn command(&self) -> Result<(PathBuf, Vec<String>), ServerError> {
        self.command_with(&shared()?)
    }

    pub(super) fn command_with(
        &self,
        shared: &Shared,
    ) -> Result<(PathBuf, Vec<String>), ServerError> {
        let choice = self.core()?;
        let version = &self.config.version_id;
        let missing = || {
            ServerError::NotInstalled(match choice.core {
                ServerCore::Vanilla => version.clone(),
                core => format!("{version} with {}", core.title()),
            })
        };
        let installed = Installed::read(self)
            .filter(|known| known.is(version, &choice))
            .ok_or_else(missing)?;
        let java = match own_java(self, &shared.runtime)? {
            Some(java) => java,
            None => shared.installed_java(&installed.java()),
        };
        let mut args = vec![
            format!("-Xmx{}", self.config.memory()?),
            // Log4Shell in 1.17 and 1.18; other versions do not know it
            NO_LOOKUPS.to_string(),
        ];
        args.extend(UTF8_CONSOLE.map(str::to_string));
        // Relative to where Java starts, in the directory of the server
        let mut needed = Vec::new();
        if installed.log_config {
            let file = format!("{STATE_DIR}/{LOG_CONFIG}");
            args.push(format!("-Dlog4j.configurationFile={file}"));
            // Without it the server would start unprotected
            needed.push(file);
        }
        // A jar of the user's own may be any of these; vanilla does not know the flags
        if installed.core.is_bukkit()
            || matches!(
                installed.core,
                ServerCore::NeoForge | ServerCore::Forge | ServerCore::Custom
            )
        {
            // Their console is for a terminal: here it would add its prompt and colors
            args.extend(["-Dterminal.jline=false", "-Dterminal.ansi=false"].map(str::to_string));
        }
        if let ServerCore::Fabric | ServerCore::Quilt = installed.core {
            let name = match installed.core {
                ServerCore::Quilt => "loader",
                _ => "fabric",
            };
            args.push(format!("-D{name}.gameJarPath={JAR}"));
        }
        let mut last = Vec::new();
        match installed.launch {
            Launch::Jar => {
                needed.push(JAR.to_string());
                last.extend(["-jar", JAR].map(str::to_string));
            }
            Launch::Own(jar) => {
                last.extend(["-jar".to_string(), jar.clone()]);
                needed.push(jar);
            }
            Launch::Classpath {
                main,
                libraries,
                args: more,
            } => {
                args.extend(more);
                let separator = if cfg!(windows) { ";" } else { ":" };
                last.extend(["-cp".to_string(), libraries.join(separator), main]);
                needed.push(JAR.to_string());
                needed.extend(libraries);
            }
            Launch::ArgumentsIn(directory) => {
                let file = format!("{directory}/{}", core::arguments_file());
                last.push(format!("@{file}"));
                needed.push(file);
            }
            Launch::File(file) => {
                last.extend(["-jar".to_string(), file.clone()]);
                needed.push(file);
            }
        }
        if !needed.iter().all(|file| self.dir.join(file).is_file()) {
            return Err(missing());
        }
        args.extend(self.config.arguments()?);
        args.extend(last);
        args.push("nogui".into());
        Ok((java, args))
    }
}

/// The Java that the servers of a directory run on: the chosen ones, and what the
/// installed versions ask for.
pub(crate) fn java_in_use(
    root: &Path,
) -> Result<(Vec<PathBuf>, Vec<JavaRequirement>), ServerError> {
    let servers = Servers::at(root);
    let (mut chosen, mut required) = (Vec::new(), Vec::new());
    for name in servers.names()? {
        let server = servers.get(&name)?;
        // Kept beside a chosen one: that may be given up again
        if let Some(known) = Installed::read(&server) {
            required.push(JavaRequirement {
                component: known.java_component,
                major: known.java_major,
            });
        }
        chosen.extend(server.config.java);
    }
    Ok((chosen, required))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extra::server::{Properties, ServerConfig};

    #[test]
    fn old_releases_get_the_file_of_mojang_whatever_the_build_date() {
        for (release, built, own) in [
            ("2014-05-14T17:29:23+00:00", "2025-08-10T00:00:00Z", false), // 1.7.10
            ("2015-07-27T09:31:11+00:00", "2025-08-10T00:00:00Z", true),  // 1.8.8
            ("2020-10-29T15:49:37+00:00", "2021-01-15T17:43:58Z", false), // 1.16.4
            ("2020-10-29T15:49:37+00:00", "2021-12-20T00:00:00Z", true),
        ] {
            assert_eq!(own_log_config(release, built), own, "{release} {built}");
        }
    }

    #[test]
    fn old_files_that_cannot_be_put_back_are_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let servers = Servers::at(tmp.path());
        let config = ServerConfig::new("1.21.1");
        let server = servers.create("my", &config, &Properties::new_server());
        let server = server.unwrap();
        let jar = server.dir.join(JAR);
        std::fs::write(&jar, "old").unwrap();
        let mut stage = Stage::new(&server.dir).unwrap();
        std::fs::write(stage.path(JAR), "new").unwrap();
        stage.files.push(JAR.to_string());
        let installed = serde_json::from_value(json!({"version": "1.21.1", "sha1": "",
            "java_component": "x", "java_major": 21}));
        let staged = Staged {
            installed: installed.unwrap(),
            stage,
        };
        let error = staged.commit(&server, || {
            // Nothing can be renamed onto a directory that is not empty
            std::fs::remove_file(&jar).unwrap();
            std::fs::create_dir_all(jar.join("in the way")).unwrap();
            Err(ServerError::Refused("no".into()))
        });
        let Err(ServerError::Io { path, .. }) = error else {
            panic!("{error:?}")
        };
        assert_eq!(std::fs::read_to_string(path.join(JAR)).unwrap(), "old");
    }

    #[test]
    fn servers_open_to_log4shell_get_the_file_of_mojang() {
        let file = |time| log_config(time).map(|config| config.url.rsplit('/').next().unwrap());
        for (time, expected) in [
            ("2012-03-29T22:00:00+00:00", None),                      // 1.2.5
            ("2013-10-25T13:00:00+00:00", Some("log4j2_17-111.xml")), // 1.7.2
            ("2016-12-21T09:29:12+00:00", Some("log4j2_17-111.xml")), // 1.11.2
            ("2017-06-02T13:50:27+00:00", Some("log4j2_112-116.xml")), // 1.12
            ("2021-01-14T16:05:32+00:00", Some("log4j2_112-116.xml")), // 1.16.5
            ("2021-06-08T11:00:40+00:00", None),                      // 1.17
            ("", None),
        ] {
            assert_eq!(file(time), expected, "{time}");
        }
    }
}
