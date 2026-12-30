//! Preparing and starting an instance.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::Duration;

use tokio::sync::mpsc;

use super::error::InstanceError;
use super::install::{Events, Shared, chosen_java};
use super::playtime::{HEARTBEAT, Session};
use super::settings::load_launch_settings;
use super::store::{Instance, Instances, Loader, one_loader};
use crate::core::config::Paths;
#[cfg(feature = "neoforge")]
use crate::core::run::NEOFORGE_JAR;
#[cfg(unix)]
use crate::core::run::descendants;
#[cfg(feature = "forge")]
use crate::core::run::{FORGE_JAR, forge_makes_client};
use crate::core::run::{
    GameHandle, GameLine, GameStream, LaunchExtras, LaunchOptions, given_version, launch_files,
    prepare_log_config, require_log_config, spawn_client_with, split_args,
};
use crate::core::version::install::InstallEvent;
use crate::extra::profiles::{
    Account, AccountWarning, DEFAULT_INSTANCE_FILE, DEFAULT_USERNAME, InstanceConfig, ProfileKind,
    default_account_at, find_profile,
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

#[derive(Clone, Default)]
#[non_exhaustive]
pub struct PlayOptions {
    /// Neither refresh tokens nor install anything.
    pub offline: bool,
    pub extras: LaunchExtras,
    /// Settings of this launch only, over those of `rml.json`, which never gets them.
    /// A loader replaces that of the instance; `game_path` is not accepted.
    pub overrides: InstanceConfig,
    /// Account values of this launch, over those of the profile.
    pub uuid: Option<String>,
    pub token: Option<String>,
    pub xuid: Option<String>,
    /// Files of this launch, as in [`LaunchOptions`]. The version of the instance
    /// is installed as usual and still names the natives and the loader.
    pub version_json: Option<String>,
    pub client_jar: Option<String>,
}

impl std::fmt::Debug for PlayOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayOptions")
            .field("offline", &self.offline)
            .field("extras", &self.extras)
            .field("overrides", &self.overrides)
            .field("uuid", &self.uuid)
            .field("token", &self.token.as_ref().map(|_| "<token>"))
            .field("xuid", &self.xuid)
            .field("version_json", &self.version_json)
            .field("client_jar", &self.client_jar)
            .finish()
    }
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
    /// A `latest` loader of the instance is replaced in `rml.json` by the release that
    /// was chosen; [`PlayOptions::overrides`] are never written.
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
        if play.overrides.game_path.is_some() {
            return Err(InstanceError::InvalidSettings(
                "an instance is played in its own directory: game_path cannot be overridden".into(),
            ));
        }
        #[cfg(not(feature = "resman-worlds"))]
        super::world_backup::check_supported(&instance.dir)?;
        let mut own = instance.config.resolved_in(&instance.dir);
        // One loader per instance: an overriding one takes the place of the other
        if play.overrides.has_loader() {
            own.clear_loader();
        }
        let mut config = play.overrides.clone();
        config.merge_missing_from(&own);
        // Account values of this launch name one too
        if config.username.is_none()
            && play.uuid.is_none()
            && play.token.is_none()
            && play.xuid.is_none()
            && let Some(account) = default_account_at(config.auth_path.as_deref())
                .map_err(|e| InstanceError::InvalidSettings(format!("default account: {e}")))?
        {
            config.apply_default_account(&account);
        }
        let version = config.version_id.clone().ok_or_else(|| {
            InstanceError::InvalidSettings("the instance has no Minecraft version".into())
        })?;
        let mut loader = one_loader(&config)?;
        if let Some((loader, _)) = &loader
            && !loader.available()
        {
            return Err(InstanceError::UnsupportedLoader(format!(
                "{loader} is not in this build"
            )));
        }
        // Before anything is downloaded: a wrong file stops the launch
        let (version_json, client_jar) = if play.version_json.is_some() || play.client_jar.is_some()
        {
            #[cfg(feature = "neoforge")]
            if play.client_jar.is_some() && matches!(loader, Some((Loader::NeoForge, _))) {
                return Err(InstanceError::Launch(NEOFORGE_JAR.into()));
            }
            #[cfg(feature = "forge")]
            if play.client_jar.is_some()
                && matches!(loader, Some((Loader::Forge, _)))
                && forge_makes_client(&version)
            {
                return Err(InstanceError::Launch(FORGE_JAR.into()));
            }
            let files = launch_files(
                Some(&version),
                play.version_json.as_deref(),
                play.client_jar.as_deref(),
            )
            .map_err(InstanceError::Launch)?;
            (files.version_json, files.client_jar)
        } else {
            (None, None)
        };
        let split = |name: &str, value: &Option<String>| {
            split_args(value.as_deref().unwrap_or(""))
                .map_err(|e| InstanceError::InvalidSettings(format!("invalid {name}: {e}")))
        };
        let jvm_args = split("jvm_args", &config.jvm_args)?;
        let game_args = split("game_args", &config.game_args)?;
        let mut extras = play.extras.clone();
        load_launch_settings(&instance.dir.join(DEFAULT_INSTANCE_FILE))?.apply(&mut extras)?;
        #[cfg(feature = "ingame")]
        {
            let file = instance.dir.join(DEFAULT_INSTANCE_FILE);
            extras.menu = crate::extra::ingame::complete(&extras.menu, Some(&file));
        }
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
        let account = Account::resolve(
            config.username.clone(),
            play.uuid.clone(),
            play.token.clone(),
            play.xuid.clone(),
            profile.as_ref(),
        );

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
            .map(|java| chosen_java(java, &shared.runtime))
            .transpose()?;

        if let Some((loader, wanted)) = &mut loader
            && wanted == LATEST
        {
            let loader = *loader;
            if play.offline {
                return Err(InstanceError::NotInstalled(format!(
                    "{loader} (no release chosen yet)"
                )));
            }
            events(PlayEvent::ResolvingLoader(loader));
            let release = latest_release(loader, &version).await?;
            wanted.clone_from(&release);
            if record_release(
                &mut instance.config,
                &play.overrides,
                loader,
                &version,
                release,
            ) {
                self.save(&instance)?;
            }
        }

        // `clean` must not remove what is being checked and installed
        let _lock = crate::core::dir_lock::shared(&[
            &shared.versions,
            &shared.libs,
            &shared.assets,
            &shared.runtime,
        ])
        .await;
        let json = shared.minecraft(&version, events).await?;
        #[cfg(any(feature = "fabric", feature = "quilt"))]
        {
            let meta = match &loader {
                #[cfg(feature = "fabric")]
                Some((Loader::Fabric, release)) => Some((&crate::extra::fabric::META, release)),
                #[cfg(feature = "quilt")]
                Some((Loader::Quilt, release)) => Some((&crate::extra::quilt::META, release)),
                _ => None,
            };
            if let (Some((kind, _)), Some((meta, release))) = (&loader, meta) {
                shared
                    .meta_loader(*kind, meta, &version, release, events)
                    .await?;
            }
        }
        if java_path.is_none() {
            shared.java(&json, events).await?;
            // The game runs with what the given JSON asks for
            if let Some(path) = &version_json {
                let given = given_version(&version, &shared.versions, path)
                    .map_err(InstanceError::Launch)?;
                shared.java(&given, events).await?;
            }
        }
        #[cfg(feature = "neoforge")]
        if let Some((Loader::NeoForge, release)) = &loader {
            let java = java_path
                .clone()
                .unwrap_or_else(|| shared.installed_java(&json));
            shared.neoforge(&version, release, &java, events).await?;
        }
        #[cfg(feature = "forge")]
        if let Some((Loader::Forge, release)) = &loader {
            let java = java_path
                .clone()
                .unwrap_or_else(|| shared.installed_java(&json));
            shared.forge(&version, release, &java, events).await?;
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
        let release = |wanted: Loader| {
            loader
                .as_ref()
                .filter(|(loader, _)| *loader == wanted)
                .map(|(_, release)| release.clone())
        };
        let options = LaunchOptions {
            native_path: if inherits || version_json.is_some() {
                String::new()
            } else {
                text(&shared.libs.join("natives").join(&version))
            },
            version_id: version,
            fabric_version: release(Loader::Fabric),
            quilt_version: release(Loader::Quilt),
            neoforge_version: release(Loader::NeoForge),
            forge_version: release(Loader::Forge),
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
                    .map_or_else(|| text(&instance.dir), |p| text(&musutils::fs::expand(p))),
            ),
            java_path: java_path.as_deref().map(text),
            runtime_path: Some(text(&shared.runtime)),
            custom_jvm_args: jvm_args,
            custom_game_args: game_args,
            version_json,
            client_jar,
        };
        let protected = if play.offline {
            require_log_config(&options)
        } else {
            prepare_log_config(&options).await
        };
        protected.map_err(InstanceError::Launch)?;
        Ok(PreparedLaunch {
            latest_log: log_path(&instance),
            options,
            extras,
        })
    }
}

/// Puts the release chosen for `latest` into the stored settings, only if it is
/// they that asked for it, and for the version they name.
fn record_release(
    stored: &mut InstanceConfig,
    overrides: &InstanceConfig,
    loader: Loader,
    minecraft: &str,
    release: String,
) -> bool {
    if loader.of(overrides).is_some()
        || stored.version_id.as_deref() != Some(minecraft)
        || loader.of(stored).as_deref() != Some(LATEST)
    {
        return false;
    }
    *loader.of_mut(stored) = Some(release);
    true
}

fn log_path(instance: &Instance) -> PathBuf {
    instance.dir.join(LATEST_LOG)
}

async fn latest_release(loader: Loader, minecraft: &str) -> Result<String, InstanceError> {
    let releases: Vec<String> = match loader {
        #[cfg(feature = "fabric")]
        Loader::Fabric => crate::extra::fabric::fetch_list(minecraft).await?,
        #[cfg(feature = "quilt")]
        Loader::Quilt => {
            let releases = crate::extra::quilt::fetch_list(minecraft).await?;
            crate::extra::quilt::latest(&releases)
                .cloned()
                .into_iter()
                .collect()
        }
        #[cfg(feature = "neoforge")]
        Loader::NeoForge => crate::extra::neoforge::fetch_list(minecraft).await?,
        #[cfg(feature = "forge")]
        Loader::Forge => crate::extra::forge::fetch_list(minecraft).await?,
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
    #[cfg(feature = "resman-worlds")]
    WorldBackedUp(&'a crate::extra::resman::worlds::BackupInfo),
    /// Leftovers of an interrupted world operation were dealt with.
    #[cfg(feature = "resman-worlds")]
    WorldsRecovered(&'a crate::extra::resman::worlds::Recovery),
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
    /// Ask it to end: `SIGTERM` to it and to what a wrapper started. On Windows its
    /// window is closed, which does nothing while it has none or if a wrapper started it.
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

#[cfg(windows)]
fn terminate(game: &GameHandle) {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SC_CLOSE,
        WM_SYSCOMMAND,
    };

    unsafe extern "system" fn close(window: HWND, pid: LPARAM) -> windows_sys::core::BOOL {
        let mut owner = 0;
        // SAFETY: `owner` outlives the call, and a window that is gone is only an error
        unsafe {
            GetWindowThreadProcessId(window, &mut owner);
            if owner as LPARAM == pid && IsWindowVisible(window) != 0 {
                // As the close button does: LWJGL 2 loses its window on a bare `WM_CLOSE`
                PostMessageW(window, WM_SYSCOMMAND, SC_CLOSE as usize, 0);
            }
        }
        1
    }

    if game.try_wait().is_some() {
        return;
    }
    let Some(pid) = game.pid() else { return };
    // SAFETY: `close` is called only until this returns
    unsafe { EnumWindows(Some(close), pid as LPARAM) };
}

#[cfg(not(any(unix, windows)))]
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
    #[cfg(feature = "resman-worlds")]
    {
        // Both callbacks report through `on_output`
        let output = std::cell::RefCell::new(&mut on_output);
        super::world_backup::before_launch(
            Path::new(&prepared.options.game_path),
            |backup| (output.borrow_mut())(LaunchOutput::WorldBackedUp(backup)),
            |recovery| (output.borrow_mut())(LaunchOutput::WorldsRecovered(recovery)),
        )?;
    }
    #[cfg(not(feature = "resman-worlds"))]
    super::world_backup::check_supported(Path::new(&prepared.options.game_path))?;
    if stops.try_recv().is_ok() {
        return Err(InstanceError::Stopped);
    }
    // Renamed or deleted since `prepare`: the game would start in a new, empty directory
    let instance = prepared.latest_log.parent().and_then(Path::parent);
    if let Some(dir) = instance.filter(|dir| !dir.join(DEFAULT_INSTANCE_FILE).is_file()) {
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        return Err(InstanceError::NotFound(name.into_owned()));
    }
    // A rollback or an upgrade may have been interrupted since `prepare`
    let game_dir = Path::new(&prepared.options.game_path);
    if super::snapshot::pending(game_dir) {
        let name = game_dir.file_name().unwrap_or_default().to_string_lossy();
        return Err(InstanceError::Interrupted(name.into_owned()));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[tokio::test]
    async fn terminate_closes_the_window() {
        let script = "Add-Type -AssemblyName System.Windows.Forms; \
            $form = New-Object Windows.Forms.Form; \
            $form.WindowState = 'Minimized'; \
            $form.Add_Shown({ [Console]::WriteLine('shown') }); \
            $form.Add_FormClosing({ [Console]::WriteLine('saved') }); \
            [Windows.Forms.Application]::Run($form); exit 7";
        let argv = ["powershell", "-NoProfile", "-Command", script].map(String::from);
        let game = crate::core::run::spawn_argv(&argv, &std::env::temp_dir(), true).unwrap();
        assert_eq!(game.next_line().await.unwrap().text, "shown");
        terminate(&game);
        let ended = async { (game.next_line().await, game.wait().await) };
        let (line, status) = tokio::time::timeout(Duration::from_secs(30), ended)
            .await
            .expect("the window was not closed");
        assert_eq!(line.unwrap().text, "saved");
        assert_eq!(status.unwrap().code(), Some(7));
    }

    #[test]
    fn only_an_instances_own_latest_is_stored() {
        let stored = InstanceConfig {
            version_id: Some("1.21".into()),
            fabric: Some(LATEST.into()),
            ..Default::default()
        };
        let record = |overrides: InstanceConfig, minecraft: &str| {
            let mut config = stored.clone();
            let saved = record_release(
                &mut config,
                &overrides,
                Loader::Fabric,
                minecraft,
                "9".into(),
            );
            assert_eq!(saved, config != stored);
            config.fabric
        };
        let none = InstanceConfig::default;
        assert_eq!(record(none(), "1.21").as_deref(), Some("9"));
        // Another version was asked for, or the loader by this launch
        assert_eq!(record(none(), "1.20").as_deref(), Some(LATEST));
        let own = InstanceConfig {
            fabric: Some(LATEST.into()),
            ..none()
        };
        assert_eq!(record(own, "1.21").as_deref(), Some(LATEST));
    }
}
