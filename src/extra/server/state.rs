//! The files of the background process in `<server>/rml-host`:
//! - `lock` is locked while it lives, and only then,
//! - `control.json` says how to reach it,
//! - `java.json` names the Java it started, for when it was killed itself,
//! - `last.json` is how the last run ended.

use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::core::ServerCore;
use super::error::ServerError;
use super::process::{Life, ProcessId};

pub(super) const STATE_DIR: &str = "rml-host";
pub(super) const CONTROL: &str = "control.json";
pub(super) const JAVA: &str = "java.json";
pub(super) const LAST: &str = "last.json";
const LOCK: &str = "lock";
/// Locked while a stopped server is backed up, restored or changed.
const BUSY: &str = "busy";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ServerState {
    #[default]
    Stopped,
    /// Java loads the world, or waits to be started again after a crash.
    Starting,
    Running,
    Stopping,
    /// It ended without being asked to.
    Crashed,
    /// The background process is gone, but Java still runs.
    Orphaned,
}

impl ServerState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ServerState::Stopped => "stopped",
            ServerState::Starting => "starting",
            ServerState::Running => "running",
            ServerState::Stopping => "stopping",
            ServerState::Crashed => "crashed",
            ServerState::Orphaned => "orphaned",
        }
    }

    /// Whether there may be a Java that has the world open.
    pub fn is_active(&self) -> bool {
        !matches!(self, ServerState::Stopped | ServerState::Crashed)
    }
}

impl std::fmt::Display for ServerState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A running server answers with the settings it was started with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ServerStatus {
    pub state: ServerState,
    pub version: String,
    /// As in [`super::Address`].
    pub address: String,
    pub port: u16,
    /// Who is online, in the order they joined.
    pub players: Vec<String>,
    /// The process of Java.
    pub pid: Option<u32>,
    /// When Java was started, in seconds since 1970.
    pub started: Option<u64>,
    /// How often it was started again after a crash since the start.
    pub restarts: u32,
    /// How the last run ended.
    pub exit: Option<String>,
    pub core: ServerCore,
    /// The installed build of the core; `None` for vanilla, and until it is installed.
    pub build: Option<String>,
}

/// How the last run ended.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Last {
    pub state: ServerState,
    pub exit: Option<String>,
}

pub(super) fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let text = serde_json::to_string(value).map_err(io::Error::other)?;
    musutils::fs::write_atomic_private(path, text)
}

/// `None` if the file is not there or not whole.
pub(super) fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Held by the background process for its life. The system frees it however that ends.
pub(super) struct HostLock(File);

impl HostLock {
    /// `None` if somebody has it.
    pub fn try_take(server: &Path) -> Result<Option<Self>, ServerError> {
        Self::try_lock(server, LOCK)
    }

    fn try_lock(server: &Path, name: &str) -> Result<Option<Self>, ServerError> {
        let dir = server.join(STATE_DIR);
        std::fs::create_dir_all(&dir).map_err(ServerError::io(&dir))?;
        let path = dir.join(name);
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(ServerError::io(&path))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(ServerError::io(&path)(e)),
        }
    }

    /// Tries again for a moment: who asks for the status has it for an instant.
    pub async fn take(server: &Path) -> Result<Option<Self>, ServerError> {
        for _ in 0..20 {
            if let Some(lock) = Self::try_take(server)? {
                return Ok(Some(lock));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Ok(None)
    }

    /// Whether a background process lives.
    pub fn held(server: &Path) -> Result<bool, ServerError> {
        Ok(Self::locked(server, LOCK)? && !Self::locked(server, BUSY)?)
    }

    /// Whether files of the stopped server are being worked on.
    pub fn busy(server: &Path) -> Result<bool, ServerError> {
        Self::locked(server, BUSY)
    }

    fn locked(server: &Path, name: &str) -> Result<bool, ServerError> {
        let path = server.join(STATE_DIR).join(name);
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(ServerError::io(&path)(e)),
        };
        // Shared, so that two that ask do not see each other
        match file.try_lock_shared() {
            Ok(()) => {
                let _ = file.unlock();
                Ok(false)
            }
            Err(TryLockError::WouldBlock) => Ok(true),
            Err(TryLockError::Error(e)) => Err(ServerError::io(&path)(e)),
        }
    }
}

impl Drop for HostLock {
    /// Closing the file is not enough: a child that another thread is just starting
    /// has it open too, until it runs its program.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Keeps a stopped server stopped while its files are worked on. Whoever asks
/// meanwhile does not take it for a background process.
pub(super) struct Maintenance {
    // Dropped in this order: the other way round there would be an instant in
    // which it looks like a background process
    _host: HostLock,
    _busy: HostLock,
}

impl Maintenance {
    /// `None` if a background process or another of these has it.
    pub fn try_take(server: &Path) -> Result<Option<Self>, ServerError> {
        let Some(busy) = HostLock::try_lock(server, BUSY)? else {
            return Ok(None);
        };
        Ok(HostLock::try_take(server)?.map(|host| Self {
            _host: host,
            _busy: busy,
        }))
    }
}

/// The Java that a killed background process left behind. Only while no other lives.
pub(super) fn orphan(server: &Path) -> Option<(ProcessId, Life)> {
    let java: ProcessId = read_json(&server.join(STATE_DIR).join(JAVA))?;
    let life = java.life();
    (life != Life::Gone).then_some((java, life))
}

pub(super) fn check_orphan(name: &str, server: &Path) -> Result<(), ServerError> {
    match orphan(server) {
        None => Ok(()),
        Some((java, life)) => Err(ServerError::Orphaned {
            name: name.to_string(),
            pid: java.pid,
            verified: life == Life::Alive,
            record: server.join(STATE_DIR).join(JAVA),
        }),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_lock_ends_although_another_has_its_file_open() {
        let temp = tempfile::tempdir().unwrap();
        let lock = HostLock::try_take(temp.path()).unwrap().unwrap();
        // As a child has it between its start and its program
        let _copy = lock.0.try_clone().unwrap();
        assert!(HostLock::try_take(temp.path()).unwrap().is_none());
        drop(lock);
        assert!(HostLock::try_take(temp.path()).unwrap().is_some());
    }
}
