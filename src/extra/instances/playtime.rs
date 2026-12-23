//! How long each instance was played, kept in `<instance>/rml-playtime`.
//!
//! Every running session has its own record, which holds the time measured by a
//! monotonic clock and is rewritten while the game runs. A lock tells whether its
//! launcher still lives. The record of a launcher that was killed is added to the
//! totals by the next session, with the time it last saved: never the time that
//! passed since, so a crash or a changed clock cannot inflate the count.

use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::error::InstanceError;
use super::store::Instances;

pub(super) const DIRECTORY: &str = "rml-playtime";
const TOTALS: &str = "total.json";
const LOCK: &str = "lock";
const SESSIONS: &str = "sessions";
/// How often a running session saves its time.
pub(super) const HEARTBEAT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Playtime {
    pub launches: u64,
    pub total_seconds: u64,
    /// The length of the session that started last.
    pub last_session_seconds: u64,
    /// When the game was last started, in seconds since 1970.
    pub last_played: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Totals {
    launches: u64,
    total_seconds: u64,
    last_session_seconds: u64,
    last_played: Option<u64>,
    /// The number of the launch `last_session_seconds` belongs to.
    last_session: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Record {
    launch: u64,
    seconds: u64,
}

impl Totals {
    fn add(&mut self, record: Record) {
        self.total_seconds = self.total_seconds.saturating_add(record.seconds);
        // Sessions may end in another order than they started
        if record.launch >= self.last_session {
            self.last_session = record.launch;
            self.last_session_seconds = record.seconds;
        }
    }
}

fn read_totals(dir: &Path) -> Result<Totals, InstanceError> {
    let path = dir.join(TOTALS);
    match std::fs::read(&path) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|source| InstanceError::Json { path, source })
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Totals::default()),
        Err(e) => Err(InstanceError::io(&path)(e)),
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let text = serde_json::to_string(value).map_err(io::Error::other)?;
    musutils::fs::write_atomic(path, text)
}

fn lock_file(path: &Path) -> io::Result<File> {
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
}

/// The records of `dir`: the file of the data, the file of the lock and the content.
fn records(dir: &Path) -> Vec<(PathBuf, PathBuf, Record)> {
    let Ok(entries) = std::fs::read_dir(dir.join(SESSIONS)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .filter_map(|path| {
            let record = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
            let lock = path.with_extension("lock");
            Some((path, lock, record))
        })
        .collect()
}

/// Adds the sessions whose launcher is gone. The caller holds the lock of `dir`.
fn recover(dir: &Path, totals: &mut Totals) -> Vec<PathBuf> {
    let mut done = Vec::new();
    for (data, lock, record) in records(dir) {
        let dead = match File::options().write(true).open(&lock) {
            Ok(file) => !matches!(
                file.try_lock(),
                Err(TryLockError::WouldBlock | TryLockError::Error(_))
            ),
            Err(e) => e.kind() == io::ErrorKind::NotFound,
        };
        if dead {
            totals.add(record);
            done.extend([data, lock]);
        }
    }
    done
}

/// Runs `change` on the totals, with recovered sessions, under the lock of `dir`.
fn update(
    dir: &Path,
    change: impl FnOnce(&mut Totals) -> io::Result<()>,
) -> Result<(), InstanceError> {
    let path = dir.join(LOCK);
    let lock = lock_file(&path).map_err(InstanceError::io(&path))?;
    lock.lock().map_err(InstanceError::io(&path))?;
    let mut totals = read_totals(dir)?;
    let done = recover(dir, &mut totals);
    change(&mut totals).map_err(InstanceError::io(dir))?;
    let path = dir.join(TOTALS);
    write_json(&path, &totals).map_err(InstanceError::io(&path))?;
    // After the totals are saved: a kill in between counts a session twice at worst
    for path in done {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}

/// A game being played. Dropped without [`Session::finish`], it is recovered like
/// the session of a killed launcher.
pub(super) struct Session {
    dir: PathBuf,
    data: PathBuf,
    lock: PathBuf,
    _held: File,
    launch: u64,
    start: Instant,
}

impl Session {
    pub(super) fn start(game_dir: &Path) -> Result<Self, InstanceError> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = game_dir.join(DIRECTORY);
        let sessions = dir.join(SESSIONS);
        std::fs::create_dir_all(&sessions).map_err(InstanceError::io(&sessions))?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let id = format!(
            "{}-{}-{}",
            std::process::id(),
            now.as_nanos(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let data = sessions.join(format!("{id}.json"));
        let lock = sessions.join(format!("{id}.lock"));
        let mut made = None;
        update(&dir, |totals| {
            let held = lock_file(&lock)?;
            // Where locks do not work the record stays until this session ends
            let _ = held.try_lock();
            totals.launches = totals.launches.saturating_add(1);
            totals.last_played = Some(now.as_secs());
            let record = Record {
                launch: totals.launches,
                seconds: 0,
            };
            write_json(&data, &record)?;
            made = Some((held, record.launch));
            Ok(())
        })?;
        let (held, launch) = made.ok_or_else(|| {
            InstanceError::io(&dir)(io::Error::other("the session was not recorded"))
        })?;
        Ok(Self {
            dir,
            data,
            lock,
            _held: held,
            launch,
            start: Instant::now(),
        })
    }

    fn record(&self) -> Record {
        Record {
            launch: self.launch,
            seconds: self.start.elapsed().as_secs(),
        }
    }

    pub(super) fn heartbeat(&self) {
        // The instance may be gone; nothing is created again
        if self.data.is_file() {
            let _ = write_json(&self.data, &self.record());
        }
    }

    pub(super) fn finish(self) -> Result<(), InstanceError> {
        if !self.data.is_file() {
            return Ok(());
        }
        let record = self.record();
        update(&self.dir, |totals| {
            totals.add(record);
            std::fs::remove_file(&self.data)?;
            let _ = std::fs::remove_file(&self.lock);
            Ok(())
        })
    }
}

impl Instances {
    /// How long the instance was played, including running sessions as far as
    /// they have saved their time.
    pub fn playtime(&self, name: &str) -> Result<Playtime, InstanceError> {
        let dir = self.get(name)?.dir.join(DIRECTORY);
        // Reading creates nothing
        let lock = File::open(dir.join(LOCK)).ok();
        if let Some(lock) = &lock {
            let _ = lock.lock_shared();
        }
        let mut totals = read_totals(&dir)?;
        for (_, _, record) in records(&dir) {
            totals.add(record);
        }
        Ok(Playtime {
            launches: totals.launches,
            total_seconds: totals.total_seconds,
            last_session_seconds: totals.last_session_seconds,
            last_played: totals.last_played,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn totals(game: &Path) -> Totals {
        read_totals(&game.join(DIRECTORY)).unwrap()
    }

    #[test]
    fn a_killed_session_counts_only_what_it_saved() {
        let game = tempfile::tempdir().unwrap();
        let dir = game.path().join(DIRECTORY);
        let session = Session::start(game.path()).unwrap();
        write_json(
            &session.data,
            &Record {
                launch: 1,
                seconds: 90,
            },
        )
        .unwrap();
        // While the launcher lives its record is left alone
        update(&dir, |_| Ok(())).unwrap();
        assert!(session.data.is_file());
        assert_eq!(totals(game.path()).total_seconds, 0);
        drop(session);
        let next = Session::start(game.path()).unwrap();
        assert_eq!(totals(game.path()).total_seconds, 90);
        assert_eq!(totals(game.path()).last_session_seconds, 90);
        next.finish().unwrap();
        let totals = totals(game.path());
        assert_eq!((totals.launches, totals.total_seconds), (2, 90));
        assert_eq!(totals.last_session_seconds, 0);
        assert_eq!(std::fs::read_dir(dir.join(SESSIONS)).unwrap().count(), 0);
    }

    #[test]
    fn simultaneous_sessions_keep_the_last_started_one() {
        let game = tempfile::tempdir().unwrap();
        let first = Session::start(game.path()).unwrap();
        let second = Session::start(game.path()).unwrap();
        write_json(
            &second.data,
            &Record {
                launch: 2,
                seconds: 5,
            },
        )
        .unwrap();
        second.finish().unwrap();
        first.finish().unwrap();
        let totals = totals(game.path());
        assert_eq!((totals.launches, totals.last_session), (2, 2));
    }
}
