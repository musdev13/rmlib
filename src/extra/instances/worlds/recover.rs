//! Cleaning up after a backup or restore that was killed.
//!
//! An operation holds a shared lock while it has temporary files; the system drops
//! it when the process dies. So under an exclusive lock every leftover is stale.

use std::fs::File;
use std::path::{Path, PathBuf};

use super::archive::{self, Tree};
use super::backup::{Worlds, check_name};

/// A backup being written, in the folder of its world.
pub(super) const PARTIAL: &str = ".partial-";
/// An unpacked backup, in `saves`.
pub(super) const STAGING: &str = ".rml-restore-";
/// The world a restore is replacing, in `saves`.
pub(super) const ASIDE: &str = ".rml-old-";
pub(super) const SAVES_LOCK: &str = ".rml-lock";
pub(super) const BACKUPS_LOCK: &str = ".lock";

/// What [`Worlds::recover`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Recovery {
    /// Worlds that were moved back to their name.
    pub restored: Vec<String>,
    /// Stale temporary files and copies that were deleted.
    pub removed: Vec<PathBuf>,
    /// Folders that hold a world with no backup of this state: left for the user.
    pub kept: Vec<PathBuf>,
}

impl Recovery {
    pub fn is_empty(&self) -> bool {
        self.restored.is_empty() && self.removed.is_empty() && self.kept.is_empty()
    }
}

fn open_lock(path: &Path) -> Option<File> {
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .ok()
}

/// Marks an operation as running until the returned file is dropped. Where locks
/// do not work nothing is ever cleaned, so going on without one is safe.
pub(super) fn busy(path: &Path) -> Option<File> {
    let file = open_lock(path)?;
    file.lock_shared().ok()?;
    Some(file)
}

/// `None` while any operation is running.
fn idle(path: &Path) -> Option<File> {
    let file = open_lock(path)?;
    file.try_lock().ok()?;
    Some(file)
}

/// Entries of `dir` with this prefix. Links are never touched.
fn leftovers(dir: &Path, prefix: &str, folder: bool) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with(prefix))
                && e.file_type()
                    .is_ok_and(|t| if folder { t.is_dir() } else { t.is_file() })
        })
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}

fn entries(dir: &Path) -> Option<Vec<std::fs::DirEntry>> {
    std::fs::read_dir(dir).ok()?.collect::<Result<_, _>>().ok()
}

impl Worlds {
    /// Whether an intact backup of `name` holds exactly the files in `world`.
    fn has_backup_of(&self, name: &str, world: &Path) -> bool {
        let Ok(tree) = Tree::read(world) else {
            return false;
        };
        // Links are not in backups
        if !tree.skipped.is_empty() {
            return false;
        }
        let fingerprint = tree.fingerprint();
        self.backups(name).is_ok_and(|backups| {
            backups.iter().any(|b| {
                archive::read_manifest(&b.path).is_ok_and(|m| m.fingerprint == fingerprint)
                    && archive::check(&b.path, None).is_ok()
            })
        })
    }

    fn recover_aside(&self, aside: &Path, recovery: &mut Recovery) {
        let Some(found) = entries(aside) else {
            return;
        };
        let [entry] = found.as_slice() else {
            // Empty: the world was never moved. More than one: not made by rml
            if found.is_empty() && std::fs::remove_dir(aside).is_ok() {
                recovery.removed.push(aside.to_path_buf());
            }
            return;
        };
        let Ok(name) = entry.file_name().into_string() else {
            return;
        };
        let world = entry.path();
        if check_name(&name).is_err() || !entry.file_type().is_ok_and(|t| t.is_dir()) {
            return;
        }
        let target = self.saves().join(&name);
        match target.symlink_metadata() {
            // Killed between the renames: this is the only copy in `saves`
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if std::fs::rename(&world, &target).is_ok() {
                    let _ = std::fs::remove_dir(aside);
                    recovery.restored.push(name);
                } else {
                    recovery.kept.push(world);
                }
            }
            // The swap was done. Deleted only if a backup has the same files
            Ok(_) if self.has_backup_of(&name, &world) => {
                if std::fs::remove_dir_all(aside).is_ok() {
                    recovery.removed.push(aside.to_path_buf());
                }
            }
            _ => recovery.kept.push(world),
        }
    }

    /// Deals with what killed backups and restores left: a world that a restore had
    /// moved away returns to its name, stale partial archives and unpacked copies
    /// are deleted. Does nothing to files of an operation that is still running.
    pub fn recover(&self) -> Recovery {
        let mut recovery = Recovery::default();
        let saves = self.saves();
        let asides = leftovers(&saves, ASIDE, true);
        let stagings = leftovers(&saves, STAGING, true);
        if (!asides.is_empty() || !stagings.is_empty())
            && let Some(_idle) = idle(&saves.join(SAVES_LOCK))
        {
            // Listed again: an operation may have ended meanwhile
            for aside in leftovers(&saves, ASIDE, true) {
                self.recover_aside(&aside, &mut recovery);
            }
            for staging in leftovers(&saves, STAGING, true) {
                // Unpacked from an archive that is still there
                let ours = entries(&staging)
                    .is_some_and(|found| found.iter().all(|e| e.file_name() == "world"));
                if ours && std::fs::remove_dir_all(&staging).is_ok() {
                    recovery.removed.push(staging);
                }
            }
        }
        let root = self.backups_root();
        let partials = || -> Vec<PathBuf> {
            self.backed_up_names()
                .unwrap_or_default()
                .iter()
                .flat_map(|name| leftovers(&root.join(name), PARTIAL, false))
                .collect()
        };
        if !partials().is_empty()
            && let Some(_idle) = idle(&root.join(BACKUPS_LOCK))
        {
            for partial in partials() {
                if std::fs::remove_file(&partial).is_ok() {
                    recovery.removed.push(partial);
                }
            }
        }
        recovery
    }
}
