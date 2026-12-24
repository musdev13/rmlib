//! Downloading everything aside, then swapping it in under a snapshot.

use std::path::{Path, PathBuf};

use super::dto::{Download, UpgradeEvent, UpgradePlan, UpgradeReport};
use super::error::UpgradeError;
use super::plan::mods_dir;
use crate::extra::instances::Instances;
use crate::extra::instances::snapshot::{Locked, TransactionError};
use crate::extra::modrinth::{download_to_sha512, hash};
use crate::extra::resman::mods::{ModLock, ModLockEntry, load_lock, parse::analyze_jar, save_lock};

const LOCK_FILE: &str = "rml-mods.lock.json";
const STAGING_PREFIX: &str = "upgrade-";

// Shared between threads, so that the future of an upgrade is `Send`
type Events<'a> = &'a (dyn Fn(UpgradeEvent) + Send + Sync);

/// A verified download and where it goes.
struct Staged {
    /// The file it replaces.
    old: Option<String>,
    name: String,
    staged: PathBuf,
    sha1: String,
}

fn check_unchanged(dir: &Path, plan: &UpgradePlan) -> Result<(), UpgradeError> {
    for upgrade in &plan.upgrades {
        let path = dir.join(&upgrade.file);
        if path.is_symlink() || !hash::sha1_file(&path).is_ok_and(|h| h == upgrade.old_sha1) {
            return Err(UpgradeError::Changed(upgrade.file.clone()));
        }
    }
    let replaced = |name: &str| plan.upgrades.iter().any(|u| u.file == name);
    let new = plan
        .upgrades
        .iter()
        .map(|u| &u.new_file)
        .chain(plan.added.iter().map(|a| &a.file));
    for name in new {
        if !replaced(name) && dir.join(name).symlink_metadata().is_ok() {
            return Err(UpgradeError::Changed(name.clone()));
        }
    }
    Ok(())
}

fn update_lock(lock: &mut ModLock, dir: &Path, files: &[Staged]) {
    for file in files {
        if let Some(old) = &file.old {
            // A file that was not locked stays unlisted
            let before = lock.entries.len();
            lock.entries.retain(|entry| entry.filename != *old);
            if lock.entries.len() == before {
                continue;
            }
        }
        let info = analyze_jar(&dir.join(&file.name)).ok();
        lock.entries.retain(|entry| entry.filename != file.name);
        lock.entries.push(ModLockEntry {
            filename: file.name.clone(),
            sha1: file.sha1.clone(),
            enabled: !file.name.ends_with(".disabled"),
            id: info.as_ref().and_then(|i| i.id.clone()),
            version: info.as_ref().and_then(|i| i.version.clone()),
        });
    }
    lock.entries.sort_by(|a, b| a.filename.cmp(&b.filename));
}

fn swap(
    dir: &Path,
    files: &[Staged],
    lock: Option<ModLock>,
    on_event: Events<'_>,
) -> Result<(), UpgradeError> {
    std::fs::create_dir_all(dir).map_err(UpgradeError::io(dir))?;
    for old in files.iter().filter_map(|f| f.old.as_ref()) {
        let path = dir.join(old);
        std::fs::remove_file(&path).map_err(UpgradeError::io(&path))?;
    }
    for file in files {
        on_event(UpgradeEvent::Installing(file.name.clone()));
        let path = dir.join(&file.name);
        std::fs::rename(&file.staged, &path).map_err(UpgradeError::io(&path))?;
    }
    if let Some(mut lock) = lock {
        update_lock(&mut lock, dir, files);
        save_lock(&dir.join(LOCK_FILE), &lock)?;
    }
    Ok(())
}

/// Downloads of an upgrade that was killed; nothing else runs while locked.
fn remove_leftovers(store: &Path) {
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

async fn stage(
    plan: &UpgradePlan,
    staging: &Path,
    on_event: Events<'_>,
) -> Result<Vec<Staged>, UpgradeError> {
    let wanted: Vec<(Option<&String>, &String, &Download)> = plan
        .upgrades
        .iter()
        .map(|u| (Some(&u.file), &u.new_file, &u.download))
        .chain(plan.added.iter().map(|a| (None, &a.file, &a.download)))
        .collect();
    let total = wanted.len();
    let mut files = Vec::with_capacity(total);
    for (done, (old, name, download)) in wanted.into_iter().enumerate() {
        on_event(UpgradeEvent::Downloading {
            file: name.clone(),
            done,
            total,
        });
        let staged = staging.join(done.to_string());
        download_to_sha512(&download.url, &staged, &download.sha512).await?;
        // The SHA-1 is what identifies the file from now on
        hash::verify_sha1(&staged, &download.sha1)?;
        files.push(Staged {
            old: old.cloned(),
            name: name.clone(),
            staged,
            sha1: download.sha1.clone(),
        });
    }
    Ok(files)
}

impl Instances {
    /// Applies a plan: downloads and verifies every file, takes an automatic
    /// snapshot and only then changes `mods`. A failure restores the snapshot;
    /// after a crash the next recovery does. A plan with problems is refused
    /// unless `ignore_problems` is set.
    pub async fn apply_upgrade(
        &self,
        plan: &UpgradePlan,
        ignore_problems: bool,
        on_event: impl Fn(UpgradeEvent) + Send + Sync,
    ) -> Result<UpgradeReport, UpgradeError> {
        if !plan.problems.is_empty() && !ignore_problems {
            return Err(UpgradeError::Blocked(plan.problems.clone()));
        }
        if plan.is_empty() {
            return Ok(UpgradeReport {
                upgraded: 0,
                added: 0,
                snapshot: None,
            });
        }
        let instance = self.get(&plan.instance)?;
        let dir = mods_dir(&instance.dir)?;
        let snapshots = self.snapshots(&plan.instance)?;
        let locked: Locked<'_> = snapshots.lock()?;
        let forward = |event| on_event(UpgradeEvent::Snapshot(event));
        locked.recover(&forward)?;

        let store = instance.dir.join(".rml");
        remove_leftovers(&store);
        let staging = tempfile::Builder::new()
            .prefix(STAGING_PREFIX)
            .tempdir_in(&store)
            .map_err(UpgradeError::io(&store))?;
        let files = stage(plan, staging.path(), &on_event).await?;

        // Fails before anything changes: a stale plan or an unreadable lock
        check_unchanged(&dir, plan)?;
        let lock_file = dir.join(LOCK_FILE);
        let lock = lock_file
            .is_file()
            .then(|| load_lock(&lock_file))
            .transpose()?;

        let label = if plan.upgrades.is_empty() {
            "before mod install"
        } else {
            "before mods upgrade"
        };
        let result = locked.transaction(label, &forward, || swap(&dir, &files, lock, &on_event));
        match result {
            Ok(((), snapshot)) => Ok(UpgradeReport {
                upgraded: plan.upgrades.len(),
                added: plan.added.len(),
                snapshot: Some(snapshot),
            }),
            Err(TransactionError::Before(e)) => Err(e.into()),
            Err(TransactionError::Change(e)) => Err(UpgradeError::RolledBack(Box::new(e))),
            Err(TransactionError::Unrestored {
                cause,
                restore,
                snapshot,
            }) => Err(UpgradeError::Snapshot(
                crate::extra::instances::SnapshotError::Unrestored {
                    cause: cause.to_string(),
                    restore: Box::new(restore),
                    snapshot,
                },
            )),
        }
    }
}
