//! Cleaning up after a backup or restore that was killed.
//!
//! An operation holds a shared lock while it has temporary files; the system drops
//! it when the process dies. So under an exclusive lock every leftover is stale.

use std::fs::File;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::archive;
use super::backup::{Worlds, check_name};
use super::progress::Work;
use crate::core::rename::rename_dir;

/// A backup being written, in the folder of its world.
pub(super) const PARTIAL: &str = ".partial-";
/// An unpacked backup, in `saves`.
pub(super) const STAGING: &str = ".rml-restore-";
/// The world a restore is replacing, in `saves`.
pub(super) const ASIDE: &str = ".rml-old-";
pub(super) const SAVES_LOCK: &str = ".rml-lock";
pub(super) const BACKUPS_LOCK: &str = ".lock";

/// Among the replaced folders, if there are several: a [`Journal`].
pub(super) const JOURNAL: &str = ".swap.json";

/// What a restore of a world with folders beside it replaces.
#[derive(Serialize, Deserialize)]
pub(super) struct Journal {
    pub world: String,
    /// The world itself is the first.
    pub parts: Vec<Part>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Part {
    /// What it adds to the name of the world.
    pub suffix: String,
    /// Whether there was one.
    pub old: bool,
    /// Whether the backup has one.
    pub new: bool,
}

impl Part {
    pub(super) fn path(&self, world: &Path) -> PathBuf {
        archive::sibling(world, &self.suffix)
    }
}

/// Deletes the replaced folders, and last what tells what they are.
pub(super) fn discard(aside: &Path) -> bool {
    let folders = entries(aside).unwrap_or_default().into_iter();
    folders
        .filter(|e| e.file_name() != JOURNAL)
        .all(|e| std::fs::remove_dir_all(e.path()).is_ok())
        && std::fs::remove_dir_all(aside).is_ok()
}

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

/// A lock that is held until this is dropped.
pub(super) struct Held(File);

impl Drop for Held {
    /// Closing the file is not enough: a child that another thread is just starting
    /// has it open too, until it runs its program.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Marks an operation as running until the returned lock is dropped. Where locks
/// do not work nothing is ever cleaned, so going on without one is safe.
pub(super) fn busy(path: &Path) -> Option<Held> {
    let file = open_lock(path)?;
    file.lock_shared().ok()?;
    Some(Held(file))
}

/// `None` while any operation is running.
fn idle(path: &Path) -> Option<Held> {
    let file = open_lock(path)?;
    file.try_lock().ok()?;
    Some(Held(file))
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
    /// Whether an intact backup of `name` holds exactly the files in `world`, maybe
    /// beside those of folders that a restore of an older backup left in place.
    fn has_backup_of(&self, name: &str, world: &Path) -> bool {
        let Ok(tree) = self.exact_tree(world) else {
            return false;
        };
        // Links are not in backups
        if !tree.skipped.is_empty() {
            return false;
        }
        let fingerprint = tree.fingerprint();
        self.backups(name).is_ok_and(|backups| {
            backups.iter().any(|b| {
                archive::read_manifest(&b.path).is_ok_and(|m| {
                    m.fingerprint == fingerprint
                        || m.world_fingerprint.as_ref() == Some(&fingerprint)
                }) && archive::check(&b.path, None, &Work::silent()).is_ok()
            })
        })
    }

    fn recover_several(&self, aside: &Path, journal: &Journal, recovery: &mut Recovery) {
        let target = self.saves().join(&journal.world);
        let old = aside.join(&journal.world);
        let known = |part: &Part| archive::part(&part.suffix) != archive::part("");
        let whole = matches!(&journal.parts[..], [world, beside @ ..]
            if world.suffix.is_empty() && beside.iter().all(known));
        if check_name(&journal.world).is_err() || !whole {
            return;
        }
        let is_there = |path: &Path| path.symlink_metadata().is_ok();
        let moved = || journal.parts.iter().any(|part| is_there(&part.path(&old)));
        if is_there(&target) {
            // Nothing was moved yet, or the swap was done
            if moved() && !self.has_backup_of(&journal.world, &old) {
                recovery.kept.push(aside.to_path_buf());
            } else if discard(aside) {
                recovery.removed.push(aside.to_path_buf());
            }
            return;
        }
        let undone = journal.parts.iter().rev().all(|part| {
            let (old, target) = (part.path(&old), part.path(&target));
            let new = part.new && (is_there(&old) || !part.old);
            // Unpacked from an archive that is still there
            (!new || !is_there(&target) || std::fs::remove_dir_all(&target).is_ok())
                && (!is_there(&old) || rename_dir(&old, &target).is_ok())
        });
        if !undone {
            recovery.kept.push(aside.to_path_buf());
        } else if discard(aside) {
            recovery.restored.push(journal.world.clone());
        }
    }

    fn recover_aside(&self, aside: &Path, recovery: &mut Recovery) {
        if let Ok(journal) = std::fs::read(aside.join(JOURNAL)) {
            // Not whole: killed while it was written, before anything was moved
            match serde_json::from_slice(&journal) {
                Ok(journal) => self.recover_several(aside, &journal, recovery),
                Err(_) if entries(aside).is_some_and(|found| found.len() == 1) => {
                    if discard(aside) {
                        recovery.removed.push(aside.to_path_buf());
                    }
                }
                Err(_) => recovery.kept.push(aside.to_path_buf()),
            }
            return;
        }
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
                if rename_dir(&world, &target).is_ok() {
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
            let ours = |name: &std::ffi::OsStr| {
                let mut suffixes = archive::SIBLINGS.iter().map(|(suffix, _)| *suffix);
                name == "world" || suffixes.any(|s| name == archive::part(s).trim_end_matches('/'))
            };
            for staging in leftovers(&saves, STAGING, true) {
                // Unpacked from an archive that is still there
                let ours = entries(&staging)
                    .is_some_and(|found| found.iter().all(|e| ours(&e.file_name())));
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

#[cfg(test)]
mod tests {
    use super::*;

    // Such as in a child that is being started
    #[test]
    fn a_copy_of_the_file_does_not_keep_the_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(SAVES_LOCK);
        let held = busy(&path).unwrap();
        let _copy = held.0.try_clone().unwrap();
        assert!(idle(&path).is_none());
        drop(held);
        assert!(idle(&path).is_some());
    }
}
