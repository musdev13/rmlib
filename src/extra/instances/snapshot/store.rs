//! The snapshots of one instance and the operations on them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;

use super::apply::{apply, changes, current_state};
use super::dto::{
    Journal, Manifest, Node, RollbackPlan, RollbackReport, SnapshotEvent, SnapshotInfo,
    SnapshotKind, State,
};
use super::error::SnapshotError;
use super::objects::{Objects, hash_file};
use super::scan::{COVERAGE, Found, is_covered, scan};
use crate::core::disk::check_space;
use crate::extra::instances::{InstanceError, Instances};
use crate::extra::profiles::DEFAULT_INSTANCE_FILE;

/// How many automatic snapshots are kept; manual ones are never pruned.
pub const KEEP_AUTOMATIC: usize = 10;
const SCHEMA: u32 = 1;

type Events<'a> = &'a dyn Fn(SnapshotEvent);

#[cfg(feature = "modrinth")]
pub(crate) const STAGING_PREFIX: &str = "upgrade-";

/// Downloads of an upgrade that was killed; nothing else runs while locked.
#[cfg(feature = "modrinth")]
pub(crate) fn remove_leftovers(store: &Path) {
    for entry in std::fs::read_dir(store).into_iter().flatten().flatten() {
        let ours = entry
            .file_name()
            .to_string_lossy()
            .starts_with(STAGING_PREFIX);
        if ours && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// [`Snapshots::pending`] of the game directory `instance`.
pub(crate) fn pending(instance: &Path) -> bool {
    Snapshots {
        instance: instance.to_path_buf(),
    }
    .pending()
}

/// The snapshots of one instance.
#[derive(Debug, Clone)]
pub struct Snapshots {
    instance: PathBuf,
}

/// The snapshot store while this process has exclusive use of it.
pub(crate) struct Locked<'a> {
    snapshots: &'a Snapshots,
    // Released when closed
    _lock: std::fs::File,
}

/// Why [`Locked::transaction`] failed.
pub(crate) enum TransactionError<E> {
    /// Nothing was changed.
    Before(SnapshotError),
    /// The change failed; the previous state is back.
    Change(E),
    /// The change failed and the previous state could not be restored.
    Unrestored {
        cause: E,
        restore: SnapshotError,
        snapshot: u64,
    },
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, SnapshotError> {
    let bytes = std::fs::read(path).map_err(SnapshotError::io(path))?;
    serde_json::from_slice(&bytes).map_err(|e| SnapshotError::invalid(path, e))
}

fn write_json(path: &Path, value: &impl serde::Serialize) -> Result<(), SnapshotError> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| SnapshotError::invalid(path, e))?;
    musutils::fs::write_atomic(path, bytes).map_err(SnapshotError::io(path))
}

impl Instances {
    /// The snapshots of an instance. Also works if `rml.json` was lost by a
    /// change that did not finish.
    pub fn snapshots(&self, name: &str) -> Result<Snapshots, SnapshotError> {
        let dir = self.dir(name)?;
        let snapshots = Snapshots { instance: dir };
        if !snapshots.instance.is_dir() {
            return Err(InstanceError::NotFound(name.to_string()).into());
        }
        if !snapshots.instance.join(DEFAULT_INSTANCE_FILE).is_file() && !snapshots.pending() {
            return Err(InstanceError::NotAnInstance(snapshots.instance).into());
        }
        Ok(snapshots)
    }
}

impl Snapshots {
    /// `<instance>/.rml/snapshots`
    fn root(&self) -> PathBuf {
        self.instance.join(".rml").join("snapshots")
    }

    fn manifest_path(&self, id: u64) -> PathBuf {
        self.root().join(format!("{id}.json"))
    }

    fn journal_path(&self) -> PathBuf {
        self.root().join("journal.json")
    }

    fn objects(&self) -> Objects {
        Objects(self.root().join("objects"))
    }

    /// Whether a rollback or an upgrade was interrupted and awaits recovery.
    pub fn pending(&self) -> bool {
        self.journal_path().symlink_metadata().is_ok()
    }

    fn ids(&self) -> Result<Vec<u64>, SnapshotError> {
        let root = self.root();
        let entries = match std::fs::read_dir(&root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(SnapshotError::io(&root)(e)),
        };
        let mut ids = Vec::new();
        for entry in entries {
            let name = entry.map_err(SnapshotError::io(&root))?.file_name();
            if let Some(id) = name
                .to_str()
                .and_then(|name| name.strip_suffix(".json"))
                .and_then(|id| id.parse().ok())
            {
                ids.push(id);
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }

    fn manifest(&self, id: u64) -> Result<Manifest, SnapshotError> {
        let path = self.manifest_path(id);
        if !path.is_file() {
            return Err(SnapshotError::NotFound(id));
        }
        let manifest: Manifest = read_json(&path)?;
        if manifest.schema != SCHEMA || manifest.id != id {
            return Err(SnapshotError::invalid(&path, "unsupported snapshot format"));
        }
        if let Some(bad) = manifest.files.keys().find(|p| !is_covered(p)) {
            return Err(SnapshotError::invalid(
                &path,
                format!("unsafe path {bad:?}"),
            ));
        }
        Ok(manifest)
    }

    /// Oldest first. A snapshot whose manifest cannot be read is left out; its file
    /// stays, and while it does no stored file is removed.
    pub fn list(&self) -> Result<Vec<SnapshotInfo>, SnapshotError> {
        let readable = |id| self.manifest(id).ok().map(|m| m.info());
        Ok(self.ids()?.into_iter().filter_map(readable).collect())
    }

    pub(crate) fn lock(&self) -> Result<Locked<'_>, SnapshotError> {
        let root = self.root();
        // A linked store would put the files of this instance somewhere else
        for dir in [
            self.instance.join(".rml"),
            root.clone(),
            root.join("objects"),
        ] {
            if dir.is_symlink() {
                return Err(SnapshotError::invalid(&dir, "must not be a symbolic link"));
            }
        }
        std::fs::create_dir_all(&root).map_err(SnapshotError::io(&root))?;
        let path = root.join("lock");
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(SnapshotError::io(&path))?;
        match lock.try_lock() {
            Ok(()) => Ok(Locked {
                snapshots: self,
                _lock: lock,
            }),
            Err(std::fs::TryLockError::WouldBlock) => Err(SnapshotError::Busy),
            Err(std::fs::TryLockError::Error(e)) => Err(SnapshotError::io(&path)(e)),
        }
    }

    /// Takes a manual snapshot, recovering an interrupted change first.
    pub fn create(
        &self,
        message: Option<&str>,
        on_event: impl Fn(SnapshotEvent),
    ) -> Result<SnapshotInfo, SnapshotError> {
        let locked = self.lock()?;
        locked.recover(&on_event)?;
        locked.take(SnapshotKind::Manual, message, &[], &on_event)
    }

    /// Deletes a snapshot and the files only it used.
    pub fn delete(&self, id: u64, on_event: impl Fn(SnapshotEvent)) -> Result<(), SnapshotError> {
        let locked = self.lock()?;
        locked.recover(&on_event)?;
        let path = self.manifest_path(id);
        if !path.is_file() {
            return Err(SnapshotError::NotFound(id));
        }
        std::fs::remove_file(&path).map_err(SnapshotError::io(&path))?;
        locked.collect_garbage();
        Ok(())
    }

    /// Undoes an interrupted rollback or upgrade. Returns the restored snapshot.
    pub fn recover(&self, on_event: impl Fn(SnapshotEvent)) -> Result<Option<u64>, SnapshotError> {
        if !self.pending() {
            return Ok(None);
        }
        self.lock()?.recover(&on_event)
    }

    /// What rolling back to `id`, by default the newest snapshot, would change.
    pub fn plan_rollback(&self, id: Option<u64>) -> Result<RollbackPlan, SnapshotError> {
        let id = match id {
            Some(id) => id,
            None => *self.ids()?.last().ok_or(SnapshotError::Empty)?,
        };
        let manifest = self.manifest(id)?;
        Ok(RollbackPlan {
            target: manifest.info(),
            changes: changes(&current_state(&self.instance, &manifest)?, &manifest.files),
        })
    }

    /// Restores the snapshot `id`. Every stored file is verified before anything
    /// changes, and the current state is saved first.
    pub fn rollback(
        &self,
        id: u64,
        on_event: impl Fn(SnapshotEvent),
    ) -> Result<RollbackReport, SnapshotError> {
        let locked = self.lock()?;
        locked.recover(&on_event)?;
        let manifest = self.manifest(id)?;
        locked.verify(&manifest)?;
        let current = current_state(&self.instance, &manifest)?;
        if changes(&current, &manifest.files).is_empty() {
            return Ok(RollbackReport {
                target: id,
                previous: None,
                changes: Vec::new(),
            });
        }
        let message = format!("before rollback to {id}");
        let result = locked.transaction(&message, &manifest.paths(), &on_event, || {
            apply(&self.instance, &self.objects(), &manifest, &on_event)
        });
        match result {
            Ok((changes, previous)) => Ok(RollbackReport {
                target: id,
                previous: Some(previous),
                changes,
            }),
            Err(TransactionError::Before(e)) => Err(e),
            Err(TransactionError::Change(e)) => Err(SnapshotError::RolledBack(Box::new(e))),
            Err(TransactionError::Unrestored {
                cause,
                restore,
                snapshot,
            }) => Err(SnapshotError::Unrestored {
                cause: cause.to_string(),
                restore: Box::new(restore),
                snapshot,
            }),
        }
    }
}

impl Locked<'_> {
    fn verify(&self, manifest: &Manifest) -> Result<(), SnapshotError> {
        let objects = self.snapshots.objects();
        let damaged: Vec<String> = manifest
            .files
            .iter()
            .filter(|(_, node)| match node {
                Node::File { sha256, .. } => !objects.verify(sha256),
                Node::Link { .. } => false,
            })
            .map(|(path, _)| path.clone())
            .collect();
        if damaged.is_empty() {
            Ok(())
        } else {
            Err(SnapshotError::Corrupt {
                id: manifest.id,
                files: damaged,
            })
        }
    }

    fn next_id(&self) -> Result<u64, SnapshotError> {
        let path = self.snapshots.root().join("next-id");
        let counted = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| text.trim().parse::<u64>().ok())
            .unwrap_or(1);
        let newest = self.snapshots.ids()?.last().map_or(1, |id| id + 1);
        let id = counted.max(newest);
        musutils::fs::write_atomic(&path, (id + 1).to_string())
            .map_err(SnapshotError::io(&path))?;
        Ok(id)
    }

    fn take(
        &self,
        kind: SnapshotKind,
        message: Option<&str>,
        also: &[String],
        on_event: Events<'_>,
    ) -> Result<SnapshotInfo, SnapshotError> {
        let objects = self.snapshots.objects();
        let mut files = State::new();
        let mut missing = Vec::new();
        for (path, found) in scan(&self.snapshots.instance, also)? {
            let node = match found {
                Found::File(file) => {
                    let (sha256, size) = hash_file(&file).map_err(SnapshotError::io(&file))?;
                    if !objects.verify(&sha256) {
                        missing.push((path.clone(), file, sha256.clone(), size));
                    }
                    Node::File { sha256, size }
                }
                Found::Link { link, dir } => {
                    on_event(SnapshotEvent::LinkNotFollowed(path.clone()));
                    Node::Link { link, dir }
                }
            };
            files.insert(path, node);
        }
        let root = self.snapshots.root();
        let sizes: HashMap<&str, u64> = missing.iter().map(|m| (&*m.2, m.3)).collect();
        check_space(&root, sizes.into_values().sum()).map_err(SnapshotError::io(&root))?;
        let mut stored = HashSet::new();
        for (path, file, sha256, _) in missing {
            // Many files can have the same content
            if stored.contains(&sha256) {
                continue;
            }
            let (sha256, size) = objects.put(&file)?;
            stored.insert(sha256.clone());
            files.insert(path, Node::File { sha256, size });
        }
        let manifest = Manifest {
            schema: SCHEMA,
            id: self.next_id()?,
            created: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            kind,
            message: message.map(str::to_string),
            coverage: COVERAGE,
            files,
        };
        write_json(&self.snapshots.manifest_path(manifest.id), &manifest)?;
        Ok(manifest.info())
    }

    fn end_journal(&self) -> Result<(), SnapshotError> {
        let path = self.snapshots.journal_path();
        std::fs::remove_file(&path).map_err(SnapshotError::io(&path))
    }

    /// Puts the snapshot `id` back and closes the journal.
    fn restore(&self, id: u64, on_event: Events<'_>) -> Result<(), SnapshotError> {
        let manifest = self.snapshots.manifest(id)?;
        self.verify(&manifest)?;
        apply(
            &self.snapshots.instance,
            &self.snapshots.objects(),
            &manifest,
            on_event,
        )?;
        self.end_journal()
    }

    pub(crate) fn recover(&self, on_event: Events<'_>) -> Result<Option<u64>, SnapshotError> {
        if !self.snapshots.pending() {
            return Ok(None);
        }
        let journal: Journal = read_json(&self.snapshots.journal_path())?;
        self.restore(journal.before, on_event)?;
        on_event(SnapshotEvent::Recovered(journal.before));
        Ok(Some(journal.before))
    }

    /// Runs `change` with an automatic snapshot to go back to if it fails or the
    /// process dies. Returns the result and the id of that snapshot. `also` are paths it
    /// changes that a snapshot might not hold.
    pub(crate) fn transaction<T, E>(
        &self,
        message: &str,
        also: &[String],
        on_event: Events<'_>,
        change: impl FnOnce() -> Result<T, E>,
    ) -> Result<(T, u64), TransactionError<E>> {
        let before = self
            .take(SnapshotKind::Auto, Some(message), also, on_event)
            .and_then(|info| {
                write_json(&self.snapshots.journal_path(), &Journal { before: info.id })?;
                Ok(info.id)
            })
            .map_err(TransactionError::Before)?;
        match change() {
            Ok(value) => {
                // A journal that stays would undo a finished change later
                if let Err(restore) = self.end_journal() {
                    return Err(TransactionError::Before(restore));
                }
                self.prune(on_event);
                Ok((value, before))
            }
            Err(cause) => match self.restore(before, on_event) {
                Ok(()) => Err(TransactionError::Change(cause)),
                Err(restore) => Err(TransactionError::Unrestored {
                    cause,
                    restore,
                    snapshot: before,
                }),
            },
        }
    }

    /// Drops the oldest automatic snapshots. Failures only leave more of them.
    fn prune(&self, on_event: Events<'_>) {
        let Ok(all) = self.snapshots.list() else {
            return;
        };
        let automatic: Vec<u64> = all
            .iter()
            .filter(|s| s.kind == SnapshotKind::Auto)
            .map(|s| s.id)
            .collect();
        for &id in &automatic[..automatic.len().saturating_sub(KEEP_AUTOMATIC)] {
            if std::fs::remove_file(self.snapshots.manifest_path(id)).is_ok() {
                on_event(SnapshotEvent::Pruned(id));
            }
        }
        self.collect_garbage();
    }

    /// Removes objects that no snapshot uses; none if any snapshot is unreadable.
    fn collect_garbage(&self) {
        let Ok(ids) = self.snapshots.ids() else {
            return;
        };
        let mut used = HashSet::new();
        for id in ids {
            let Ok(manifest) = self.snapshots.manifest(id) else {
                return;
            };
            for node in manifest.files.into_values() {
                if let Node::File { sha256, .. } = node {
                    used.insert(sha256);
                }
            }
        }
        let Ok(groups) = std::fs::read_dir(self.snapshots.objects().0) else {
            return;
        };
        for group in groups.flatten() {
            // Also leftovers of interrupted writes
            if !group.file_type().is_ok_and(|kind| kind.is_dir()) {
                let _ = std::fs::remove_file(group.path());
                continue;
            }
            for object in std::fs::read_dir(group.path())
                .into_iter()
                .flatten()
                .flatten()
            {
                if object
                    .file_name()
                    .to_str()
                    .is_none_or(|name| !used.contains(name))
                {
                    let _ = std::fs::remove_file(object.path());
                }
            }
            let _ = std::fs::remove_dir(group.path());
        }
    }
}
