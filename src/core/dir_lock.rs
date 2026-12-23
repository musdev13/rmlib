//! Locks that keep `clean` away from shared directories while files are added.
//!
//! Every installation holds a shared lock on `<dir>/.rml-lock` of each directory it
//! writes to; `clean` needs the exclusive one and never waits for it.

use std::fs::{File, TryLockError};
use std::path::Path;
use std::time::Duration;

pub(crate) const FILE_NAME: &str = ".rml-lock";
const RETRY: Duration = Duration::from_millis(200);

/// Released when dropped.
pub(crate) struct DirLocks(#[allow(dead_code)] Vec<File>);

fn open(dir: &Path) -> std::io::Result<File> {
    std::fs::create_dir_all(dir)?;
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(FILE_NAME))
}

/// Waits while the directories are being cleaned. A directory that cannot be
/// locked is left out: the installation reports what is wrong with it.
pub(crate) async fn shared(dirs: &[&Path]) -> DirLocks {
    let mut locks = Vec::new();
    for dir in dirs {
        let Ok(file) = open(dir) else { continue };
        loop {
            match file.try_lock_shared() {
                Ok(()) => {
                    locks.push(file);
                    break;
                }
                Err(TryLockError::WouldBlock) => tokio::time::sleep(RETRY).await,
                Err(TryLockError::Error(_)) => break,
            }
        }
    }
    DirLocks(locks)
}

/// The exclusive lock of every directory, or the one that is in use.
#[cfg(feature = "instances")]
pub(crate) fn exclusive<'a>(dirs: &[&'a Path]) -> Result<DirLocks, (&'a Path, std::io::Error)> {
    let mut locks = Vec::new();
    for &dir in dirs {
        let file = open(dir).map_err(|e| (dir, e))?;
        file.try_lock().map_err(|e| (dir, e.into()))?;
        locks.push(file);
    }
    Ok(DirLocks(locks))
}
