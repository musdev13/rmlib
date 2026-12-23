//! Preparing and starting an instance.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::Duration;

use tokio::sync::mpsc;

use super::error::InstanceError;
use super::install::{Events, Shared};
use super::playtime::{HEARTBEAT, Session};
use super::settings::load_launch_settings;
use super::store::{Instance, Instances, Loader};
use crate::core::config::Paths;
#[cfg(unix)]
use crate::core::run::descendants;
use crate::core::run::{
    GameHandle, GameLine, GameStream, LaunchExtras, LaunchOptions, spawn_client_with, split_args,
};
use crate::core::version::install::InstallEvent;
use crate::extra::profiles::{
    Account, AccountWarning, DEFAULT_INSTANCE_FILE, DEFAULT_USERNAME, ProfileKind, find_profile,
};

const DEFAULT_RAM: &str = "4G";
const LATEST: &str = "latest";
/// The game output of the last launch, inside the instance directory.
const LATEST_LOG: &str = "logs/rml-latest.log";
// A process started by the game can hold the output open after the game is gone
const DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug)]
#[non_exhaustive]
pub enum PlayEvent {
    Account(AccountWarning),
    ResolvingLoader(Loader),
    InstallingMinecraft {
        version: String,
    },
    InstallingLoader {
        loader: Loader,
        version: String,
    },
    InstallingJava {
        major: u32,
    },
    /// Stage and progress of the current installation.
    Install(InstallEvent),
    /// Offline: something is absent and the game may fail.
    MissingFiles(String),
    /// Ely.by is on but `authlib-injector.jar` is not installed.
    ElyPatchMissing(PathBuf),
}

#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct PlayOptions {
    /// Neither refresh tokens nor install anything.
    pub offline: bool,
    pub extras: LaunchExtras,
}

/// Everything needed to start an installed instance, also usable with
/// [`build_command_with`](crate::core::run::build_command_with); pass `true` as its
/// `logs` argument to keep messages off stdout.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct PreparedLaunch {
    pub options: LaunchOptions,
    pub extras: LaunchExtras,
    /// `<instance>/logs/rml-latest.log`
    pub latest_log: PathBuf,
}

impl Instances {
    /// Resolves the account, installs what is missing and returns the launch settings.
    /// Needs no network when everything is installed and the token is fresh.
    /// A `latest` loader is replaced in `rml.json` by the release that was chosen.
    pub async fn prepare(
        &self,
        name: &str,
        play: &PlayOptions,
        on_event: impl Fn(PlayEvent) + Send + Sync,
    ) -> Result<PreparedLaunch, InstanceError> {
        let events: Events<'_> = &on_event;
        let mut instance = self.get(name)?;
        if self.snapshots(name).is_ok_and(|s| s.pending()) {
            return Err(InstanceError::Interrupted(name.to_string()));
        }
        let config = instance.config.clone();
        let version = config.version_id.clone().ok_or_else(|| {
            InstanceError::InvalidSettings("the instance has no Minecraft version".into())
        })?;
        if config.fabric.is_some() && config.neoforge.is_some() {
            return Err(InstanceError::InvalidSettings(
                "an instance has one mod loader: Fabric or NeoForge".into(),
            ));
        }
        if config.fabric.is_some() && !cfg!(feature = "fabric") {
            return Err(InstanceError::UnsupportedLoader(
                "Fabric is not in this build".into(),
            ));
        }
        if config.neoforge.is_some() && !cfg!(feature = "neoforge") {
            return Err(InstanceError::UnsupportedLoader(
                "NeoForge is not in this build".into(),
            ));
        }
        let split = |name: &str, value: &Option<String>| {
            split_args(value.as_deref().unwrap_or(""))
                .map_err(|e| InstanceError::InvalidSettings(format!("invalid {name}: {e}")))
        };
        let jvm_args = split("jvm_args", &config.jvm_args)?;
        let game_args = split("game_args", &config.game_args)?;
        let mut extras = play.extras.clone();
        load_launch_settings(&instance.dir.join(DEFAULT_INSTANCE_FILE))?.apply(&mut extras)?;
        // Before anything is downloaded: a missing wrapper stops the launch
        extras.command_prefix().map_err(InstanceError::Launch)?;

        // Before anything is downloaded: a missing profile must not turn into offline play
        let ely = config.ely.unwrap_or(false);
        let profile = if config.profile.unwrap_or(false) {
            let username = config.username.as_deref().unwrap_or(DEFAULT_USERNAME);
            let kind = if ely {
                ProfileKind::Ely
            } else {
                ProfileKind::Ms
            };
            let found = find_profile(
                config.auth_path.as_deref(),
                kind,
                username,
                !play.offline,
                |warning| events(PlayEvent::Account(warning)),
            )
            .await;
            Some(found.ok_or_else(|| InstanceError::ProfileMissing {
                username: username.to_string(),
                kind,
            })?)
        } else {
            None
        };
        let account = Account::resolve(config.username.clone(), None, None, None, profile.as_ref());

        let configured = |own: &Option<PathBuf>, read: fn(&Paths) -> PathBuf| match own {
            Some(path) => Ok::<_, InstanceError>(musutils::fs::expand(path)),
            None => Ok(read(&Paths::load()?)),
        };
        let shared = Shared {
            versions: configured(&config.versions, Paths::versions_pathbuf)?,
            assets: configured(&config.assets, Paths::assets_pathbuf)?,
            libs: configured(&config.libs, Paths::libs_pathbuf)?,
            runtime: Paths::load()?.runtime_pathbuf(),
            offline: play.offline,
        };
        let java_path = config
            .java
            .as_ref()
            .map(|java| {
                crate::core::java::resolve_java(&java.to_string_lossy(), &shared.runtime)
                    // A relative path must work from the installer's directory too
                    .map(|path| {
                        if path.components().count() > 1 {
                            musutils::fs::expand(path)
                        } else {
                            path
                        }
                    })
                    .map_err(InstanceError::Java)
            })
            .transpose()?;

        for loader in [Loader::Fabric, Loader::NeoForge] {
            let wanted = match loader {
                Loader::Fabric => &mut instance.config.fabric,
                Loader::NeoForge => &mut instance.config.neoforge,
            };
            if wanted.as_deref() != Some(LATEST) {
                continue;
            }
            if play.offline {
                return Err(InstanceError::NotInstalled(format!(
                    "{loader} (no release chosen yet)"
                )));
            }
            events(PlayEvent::ResolvingLoader(loader));
            *wanted = Some(latest_release(loader, &version).await?);
            self.save(&instance)?;
        }
        let fabric = instance.config.fabric.clone();
        let neoforge = instance.config.neoforge.clone();

        // `clean` must not remove what is being checked and installed
        let _lock = crate::core::dir_lock::shared(&[
            &shared.versions,
            &shared.libs,
            &shared.assets,
            &shared.runtime,
        ])
        .await;
        let json = shared.minecraft(&version, events).await?;
        #[cfg(feature = "fabric")]
        if let Some(loader) = &fabric {
            shared.fabric(&version, loader, events).await?;
        }
        if java_path.is_none() {
            shared.java(&json, events).await?;
        }
        #[cfg(feature = "neoforge")]
        if let Some(loader) = &neoforge {
            let java = java_path
                .clone()
                .unwrap_or_else(|| shared.installed_java(&json));
            shared.neoforge(&version, loader, &java, events).await?;
        }
        #[cfg(feature = "ely")]
        {
            let patch = shared.libs.join("authlib-injector.jar");
            if ely && !config.betafix.unwrap_or(false) && !patch.is_file() {
                events(PlayEvent::ElyPatchMissing(patch));
            }
        }

        let text = |path: &Path| path.to_string_lossy().into_owned();
        // An inherited client JAR moves the natives to the parent's directory: left to the launcher
        let inherits = std::fs::read(
            shared
                .versions
                .join(&version)
                .join(format!("{version}.json")),
        )
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|json| !json["inheritsFrom"].is_null() || !json["jar"].is_null());
        let options = LaunchOptions {
            native_path: if inherits {
                String::new()
            } else {
                text(&shared.libs.join("natives").join(&version))
            },
            version_id: version,
            fabric_version: fabric,
            neoforge_version: neoforge,
            ram_count: config.ram.clone().unwrap_or_else(|| DEFAULT_RAM.into()),
            username: account.username,
            profile_name: account.profile_name,
            uuid: account.uuid,
            xuid: account.xuid,
            token: account.token,
            ely: ely && cfg!(feature = "ely"),
            betafix: config.betafix.unwrap_or(false),
            versions_path: text(&shared.versions),
            assets_path: text(&shared.assets),
            libs_path: text(&shared.libs),
            game_path: text(&instance.dir),
            spawn_path: Some(
                config
                    .spawn_path
                    .as_deref()
                    .map_or_else(|| text(&instance.dir), text),
            ),
            java_path: java_path.as_deref().map(text),
            runtime_path: Some(text(&shared.runtime)),
            custom_jvm_args: jvm_args,
            custom_game_args: game_args,
        };
        Ok(PreparedLaunch {
            latest_log: log_path(&instance),
            options,
            extras,
        })
    }
}

fn log_path(instance: &Instance) -> PathBuf {
    instance.dir.join(LATEST_LOG)
}

async fn latest_release(loader: Loader, minecraft: &str) -> Result<String, InstanceError> {
    let releases: Vec<String> = match loader {
        #[cfg(feature = "fabric")]
        Loader::Fabric => crate::extra::fabric::fetch_list(minecraft).await?,
        #[cfg(feature = "neoforge")]
        Loader::NeoForge => crate::extra::neoforge::fetch_list(minecraft).await?,
        #[allow(unreachable_patterns)]
        _ => Vec::new(),
    };
    // Newest first; a stable one if there is any
    releases
        .iter()
        .find(|v| !v.contains("beta"))
        .or_else(|| releases.first())
        .cloned()
        .ok_or_else(|| InstanceError::NoLoaderRelease {
            loader: loader.as_str(),
            minecraft: minecraft.to_string(),
        })
}

/// What happens while [`launch`] runs the game.
#[non_exhaustive]
pub enum LaunchOutput<'a> {
    Line(&'a GameLine),
    /// The latest log cannot be written; the game goes on.
    LogFailed {
        path: &'a Path,
        error: &'a std::io::Error,
    },
    /// A world was backed up before the game started.
    WorldBackedUp(&'a super::worlds::BackupInfo),
    /// Leftovers of an interrupted world operation were dealt with.
    WorldsRecovered(&'a super::worlds::Recovery),
}

fn open_log(path: &Path) -> std::io::Result<std::fs::File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // A fresh file, never the target of a link left in its place
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let file = std::fs::File::create_new(path)?;
    // Windows gives a file recreated at once the creation time of the old one,
    // and `crash` takes it for the start of the run
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTimesExt;
        let now = std::fs::FileTimes::new().set_created(std::time::SystemTime::now());
        let _ = file.set_times(now);
    }
    Ok(file)
}

fn create_log(path: &Path) -> Result<(PathBuf, std::fs::File), InstanceError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(InstanceError::io(parent))?;
    }
    let file = std::fs::File::create(path).map_err(InstanceError::io(path))?;
    Ok((path.to_path_buf(), file))
}

/// What a caller of [`launch_stoppable`] asks of the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// Ask it to end: `SIGTERM` to it and to what a wrapper started. Elsewhere
    /// than on Unix nothing is sent, and the game is only waited for.
    Terminate,
    /// Kill it.
    Kill,
}

fn stop_game(game: &GameHandle, stop: Stop) {
    match stop {
        Stop::Kill => game.kill(),
        Stop::Terminate => terminate(game),
    }
}

#[cfg(unix)]
fn terminate(game: &GameHandle) {
    // A process that was waited for may have given its number away
    if game.try_wait().is_some() {
        return;
    }
    let Some(pid) = game.pid() else { return };
    for pid in std::iter::once(pid).chain(descendants(pid)) {
        if let Ok(pid) = libc::pid_t::try_from(pid)
            && pid > 1
        {
            // SAFETY: no memory is involved; one process, never a group
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
    }
}

#[cfg(not(unix))]
fn terminate(_game: &GameHandle) {}

/// Starts the game and waits for it. The output goes to `on_output`, to the latest log
/// of the instance, and to `log_file` if given. The access token is masked in both files.
pub async fn launch(
    prepared: &PreparedLaunch,
    log_file: Option<&Path>,
    on_output: impl FnMut(LaunchOutput<'_>),
) -> Result<ExitStatus, InstanceError> {
    let (_, mut never) = mpsc::channel(1);
    launch_stoppable(prepared, log_file, on_output, &mut never).await
}

/// [`launch`] that can be told to end the game through `stops`, and still waits for
/// it and records the time played. A stop sent before the game is started gives
/// [`InstanceError::Stopped`]. A launcher that handles signals uses this: one that
/// dies of them loses the time since it was last saved.
pub async fn launch_stoppable(
    prepared: &PreparedLaunch,
    log_file: Option<&Path>,
    mut on_output: impl FnMut(LaunchOutput<'_>),
    stops: &mut mpsc::Receiver<Stop>,
) -> Result<ExitStatus, InstanceError> {
    // Short values such as "null" are no secrets and would mangle the text
    let token = Some(prepared.options.token.as_str()).filter(|t| t.len() >= 16);
    // Both callbacks report through `on_output`
    let output = std::cell::RefCell::new(&mut on_output);
    super::worlds::before_launch(
        Path::new(&prepared.options.game_path),
        |backup| (output.borrow_mut())(LaunchOutput::WorldBackedUp(backup)),
        |recovery| (output.borrow_mut())(LaunchOutput::WorldsRecovered(recovery)),
    )?;
    if stops.try_recv().is_ok() {
        return Err(InstanceError::Stopped);
    }
    let game = spawn_client_with(&prepared.options, &prepared.extras, true)
        .await
        .map_err(InstanceError::Launch)?;

    // Opened after the start: a failed launch keeps the previous logs
    let mut logs: Vec<(PathBuf, std::fs::File)> = Vec::new();
    if let Some(path) = log_file {
        match create_log(&musutils::fs::expand(path)) {
            Ok(log) => logs.push(log),
            Err(error) => {
                game.kill();
                let _ = game.wait().await;
                return Err(error);
            }
        }
    }
    let latest = &prepared.latest_log;
    if logs.iter().all(|(path, _)| path != latest) {
        match open_log(latest) {
            Ok(file) => logs.push((latest.clone(), file)),
            Err(error) => on_output(LaunchOutput::LogFailed {
                path: latest,
                error: &error,
            }),
        }
    }
    // Time is counted for instances only, and never stops the game
    let game_dir = Path::new(&prepared.options.game_path);
    let session = game_dir
        .join(DEFAULT_INSTANCE_FILE)
        .is_file()
        .then(|| Session::start(game_dir).ok())
        .flatten();
    let mut heartbeat =
        tokio::time::interval_at(tokio::time::Instant::now() + HEARTBEAT, HEARTBEAT);
    let beat = || {
        if let Some(session) = &session {
            session.heartbeat();
        }
    };
    let mut exited = false;
    loop {
        tokio::select! {
            line = game.next_line() => {
                let Some(line) = line else { break };
                let stream = match line.stream {
                    GameStream::Stdout => "stdout",
                    GameStream::Stderr => "stderr",
                };
                let text = match token {
                    Some(token) => line.text.replace(token, "<token>"),
                    None => line.text.clone(),
                };
                let entry = format!("[{stream}] {text}\n");
                logs.retain_mut(|(path, file)| match file.write_all(entry.as_bytes()) {
                    Ok(()) => true,
                    Err(error) => {
                        on_output(LaunchOutput::LogFailed { path, error: &error });
                        false
                    }
                });
                on_output(LaunchOutput::Line(&line));
            }
            _ = heartbeat.tick() => beat(),
            Some(stop) = stops.recv() => stop_game(&game, stop),
            _ = game.wait(), if !exited => exited = true,
            _ = tokio::time::sleep(DRAIN_TIMEOUT), if exited => break,
        }
    }
    // The game can close its output long before it exits
    let status = loop {
        tokio::select! {
            status = game.wait() => break status,
            _ = heartbeat.tick() => beat(),
            Some(stop) = stops.recv() => stop_game(&game, stop),
        }
    };
    if let Some(session) = session {
        let _ = session.finish();
    }
    let status = status.map_err(InstanceError::Launch)?;
    // Only for a failed run: `crash` tells a killed game from the log
    if !status.success() {
        let entry = format!("[rml] game process exited with status: {status}\n");
        for (path, file) in &mut logs {
            if let Err(error) = file.write_all(entry.as_bytes()) {
                on_output(LaunchOutput::LogFailed {
                    path,
                    error: &error,
                });
            }
        }
    }
    Ok(status)
}
