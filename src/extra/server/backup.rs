//! Backups of the world. A running server stops saving while the world is copied,
//! and its background process does the whole of it: whoever asked may go away, and
//! saving is turned on again all the same.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::{Instant, timeout};

use super::client::ServerClient;
use super::control::{Host, Op};
use super::core::ServerCore;
use super::error::ServerError;
use super::log_line::{self, Event};
use super::state::{HostLock, Maintenance, ServerState, check_orphan};
use super::store::{Server, Servers};
use crate::extra::resman::worlds::{
    BackupInfo, BackupOptions, BackupReason, RestoreOptions, Restored,
};

/// How long a running server may take to say that the world is saved.
pub const SAVE_TIMEOUT: Duration = Duration::from_secs(60);
/// Longer than any copy of a world.
const COPY_TIME: Duration = Duration::from_secs(6 * 3600);
/// For a server to take a command.
const TYPE_TIME: Duration = Duration::from_secs(5);

/// What [`Servers::backup`] made.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ServerBackup {
    pub backup: BackupInfo,
    /// How many old ones were deleted.
    pub removed: usize,
    /// Saving was turned off before, by whoever runs the server, and still is.
    pub saving_was_off: bool,
}

impl ServerClient {
    /// Returns when the backup is made, which can take long.
    pub(super) fn backup(
        &self,
        keep: Option<u32>,
        wait: Duration,
    ) -> Result<ServerBackup, ServerError> {
        let wait = wait.as_millis() as u64;
        self.call(&Op::Backup { keep, wait }, COPY_TIME)
    }
}

impl Servers {
    /// Keeps the server stopped until the result is dropped.
    pub(super) fn stopped(&self, server: &Server) -> Result<Maintenance, ServerError> {
        self.check_no_host(server)?;
        // A child that another thread is just starting has the lock file open too,
        // until it runs its program
        let until = Instant::now() + Duration::from_millis(300);
        let held = loop {
            if let Some(held) = Maintenance::try_take(&server.dir)? {
                break held;
            }
            if Instant::now() >= until {
                return Err(ServerError::Busy(server.name.clone()));
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        check_orphan(&server.name, &server.dir)?;
        // A change of its mods or plugins may have been killed
        super::content::recover(&server.dir)?;
        Ok(held)
    }

    /// Backs up the world, also of a running server, and then keeps only the `keep`
    /// newest backups if that is given. A running Folia is refused: it has no
    /// `save-all`. `wait` is how long a running server may take
    /// to save, usually [`SAVE_TIMEOUT`].
    pub fn backup(
        &self,
        name: &str,
        keep: Option<u32>,
        wait: Duration,
    ) -> Result<ServerBackup, ServerError> {
        let server = self.get(name)?;
        if HostLock::held(&server.dir)? {
            match self.connect(name) {
                // It ended meanwhile
                Err(ServerError::NotRunning(_)) => {}
                client => return client?.backup(keep, wait),
            }
        }
        let _stopped = self.stopped(&server)?;
        let worlds = server.worlds();
        worlds.recover();
        let world = server.world_name()?;
        let backup = worlds.backup(&world, &BackupOptions::default())?;
        let removed = match keep {
            Some(keep) => worlds.rotate(&world, keep, None)?.len(),
            None => 0,
        };
        Ok(ServerBackup {
            backup,
            removed,
            saving_was_off: false,
        })
    }

    /// Backups of the world of a server, newest first.
    pub fn backups(&self, name: &str) -> Result<Vec<BackupInfo>, ServerError> {
        let server = self.get(name)?;
        Ok(server.worlds().backups(&server.world_name()?)?)
    }

    /// Puts a backup of a stopped server's world back, the newest one if `backup` is
    /// `None`. The world it replaces is backed up first.
    pub fn restore(&self, name: &str, backup: Option<&str>) -> Result<Restored, ServerError> {
        let server = self.get(name)?;
        let _stopped = self.stopped(&server)?;
        let worlds = server.worlds();
        worlds.recover();
        let options = RestoreOptions {
            backup: backup.map(str::to_string),
            replace: true,
            ..Default::default()
        };
        Ok(worlds.restore(&server.world_name()?, &options)?)
    }

    /// Before a start: if the settings ask for it and the world has changed, backs it
    /// up and drops the old backups made this way.
    pub fn backup_before_start(&self, name: &str) -> Result<Option<BackupInfo>, ServerError> {
        let server = self.get(name)?;
        let Some(keep) = server.config.backup_before_start else {
            return Ok(None);
        };
        let _stopped = self.stopped(&server)?;
        let worlds = server.worlds();
        worlds.recover();
        if !server.world()?.join("level.dat").is_file() {
            return Ok(None);
        }
        let world = server.world_name()?;
        let options = BackupOptions {
            reason: BackupReason::Launch,
            ..Default::default()
        };
        let backup = worlds.backup_if_changed(&world, &options)?;
        if backup.is_some() {
            worlds.rotate(&world, keep, Some(BackupReason::Launch))?;
        }
        Ok(backup)
    }
}

impl Host {
    /// The background process's part of [`Servers::backup`].
    pub(super) async fn backup(
        &self,
        keep: Option<u32>,
        wait: Duration,
    ) -> Result<ServerBackup, String> {
        let _pause = self
            .pause
            .try_lock()
            .map_err(|_| "a backup of this server is being made already")?;
        let (pid, cursor) = {
            let inner = self.lock();
            if inner.status.state != ServerState::Running {
                return Err("the server is not ready: try again when it runs".into());
            }
            if inner.status.core == ServerCore::Folia {
                return Err(
                    "Folia cannot save its world when asked to: stop the server to back it up"
                        .into(),
                );
            }
            (inner.status.pid, inner.console.last())
        };
        let mut was_off = false;
        let save = if self.flush {
            "save-all flush"
        } else {
            "save-all"
        };
        // As one, so that no command of a client gets between them
        let saved = match self.type_lines(&["save-off", save]).await {
            Ok(()) => self.save(cursor, wait, &mut was_off).await,
            failed => failed,
        };
        let made = match saved {
            Ok(()) => self.copy(keep, pid).await,
            Err(e) => Err(e),
        };
        // Whatever happened; a server that ended has nothing left to turn on
        if !was_off && self.lock().status.pid == pid {
            let on = self.type_lines(&["save-on"]).await;
            if let (Err(e), Ok(_)) = (on, &made) {
                return Err(format!("the backup was made, but saving is still off: {e}"));
            }
        }
        made.map(|mut made| {
            made.saving_was_off = was_off;
            made
        })
    }

    async fn type_lines(&self, commands: &[&str]) -> Result<(), String> {
        let input = self.lock().input.clone();
        let input = input.ok_or("the server is not running now")?;
        match timeout(TYPE_TIME, input.send(commands.join("\n"))).await {
            Ok(Ok(())) => {
                self.update(|inner| {
                    for command in commands {
                        inner.console.push(format!("> {command}"));
                    }
                });
                Ok(())
            }
            _ => Err("the server does not read its commands".into()),
        }
    }

    /// Waits until the server says that the world is written.
    async fn save(
        &self,
        mut cursor: u64,
        wait: Duration,
        was_off: &mut bool,
    ) -> Result<(), String> {
        // Until saving is off, "saved" is the answer to an earlier command
        let mut off = false;
        let until = Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let found = self.lines(cursor, left).await;
            cursor = found["next"].as_u64().unwrap_or(cursor);
            let lines = found["lines"].as_array().into_iter().flatten();
            for line in lines.filter_map(|line| line.as_str()) {
                match log_line::event(line) {
                    Some(Event::SavingOff) => off = true,
                    Some(Event::SavingWasOff) => (off, *was_off) = (true, true),
                    Some(Event::Saved) if off => return Ok(()),
                    _ => {}
                }
            }
            if self.lock().status.state != ServerState::Running {
                return Err("the server stopped before the world was saved".into());
            }
            if Instant::now() >= until {
                return Err(format!(
                    "the server did not say within {} seconds that the world is saved: no backup was made",
                    wait.as_secs()
                ));
            }
        }
    }

    async fn copy(&self, keep: Option<u32>, pid: Option<u32>) -> Result<ServerBackup, String> {
        let (worlds, world) = self.world.clone();
        let made = tokio::task::spawn_blocking(move || {
            // Java holds the lock of the world, and saving is off
            let options = BackupOptions {
                force: true,
                ..Default::default()
            };
            worlds.backup(&world, &options).map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())??;
        // A server that stops saves everything, also with saving off
        let status = self.lock().status.clone();
        if status.state != ServerState::Running || status.pid != pid {
            let _ = std::fs::remove_file(&made.path);
            return Err("the server stopped while the world was copied: no backup was made".into());
        }
        let removed = match keep {
            Some(keep) => {
                let (worlds, world) = &self.world;
                let removed = worlds.rotate(world, keep, None);
                removed.map_err(|e| e.to_string())?.len()
            }
            None => 0,
        };
        Ok(ServerBackup {
            backup: made,
            removed,
            saving_was_off: false,
        })
    }
}
