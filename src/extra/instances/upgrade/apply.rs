//! Downloading everything aside, then swapping it in under a snapshot.

use std::path::{Path, PathBuf};

use super::dto::{Download, UpgradeEvent, UpgradeKind, UpgradePlan, UpgradeReport};
use super::error::UpgradeError;
use super::plan::folder;
use super::references::References;
#[cfg(feature = "resman-mods")]
use super::{compat, lock};
use crate::core::disk::check_space;
use crate::extra::instances::Instances;
use crate::extra::instances::playtime::running;
use crate::extra::instances::snapshot::{
    Locked, STAGING_PREFIX, TransactionError, remove_leftovers,
};
use crate::extra::modrinth::{download_to_sha512, hash};

// Shared between threads, so that the future of an upgrade is `Send`
type Events<'a> = &'a (dyn Fn(UpgradeEvent) + Send + Sync);

/// A verified download and where it goes.
pub(crate) struct Staged {
    /// The file it replaces.
    pub old: Option<String>,
    pub name: String,
    pub(crate) staged: PathBuf,
    #[cfg(feature = "resman-mods")]
    pub sha1: String,
}

pub(crate) fn check_unchanged(dir: &Path, plan: &UpgradePlan) -> Result<(), UpgradeError> {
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

fn swap(dir: &Path, files: &[Staged], on_event: Events<'_>) -> Result<(), UpgradeError> {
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
    Ok(())
}

pub(crate) async fn stage(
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
    let size = wanted.iter().map(|(_, _, download)| download.size).sum();
    check_space(staging, size).map_err(UpgradeError::io(staging))?;
    let total = wanted.len();
    let mut files = Vec::with_capacity(total);
    for (done, (old, name, download)) in wanted.into_iter().enumerate() {
        on_event(UpgradeEvent::Downloading {
            file: name.clone(),
            done,
            total,
        });
        let staged = staging.join(done.to_string());
        match (&download.here, &download.sha512) {
            (Some(here), _) => {
                let mut original = std::fs::File::open(here).map_err(UpgradeError::io(here))?;
                std::fs::File::create(&staged)
                    .and_then(|mut copy| std::io::copy(&mut original, &mut copy))
                    .map_err(UpgradeError::io(&staged))?;
            }
            (None, Some(sha512)) => {
                download_to_sha512(&download.url, &staged, sha512).await?;
            }
            #[cfg(feature = "curseforge")]
            (None, None) => {
                if let Some(client) = &plan.curseforge {
                    let (url, sha1) = (&download.url, &download.sha1);
                    client.download(url, &staged, sha1).await?;
                }
            }
            #[cfg(not(feature = "curseforge"))]
            (None, None) => {}
        }
        // The SHA-1 is what identifies the file from now on
        hash::verify_sha1(&staged, &download.sha1)?;
        files.push(Staged {
            old: old.cloned(),
            name: name.clone(),
            staged,
            #[cfg(feature = "resman-mods")]
            sha1: download.sha1.clone(),
        });
    }
    Ok(files)
}

impl Instances {
    /// Applies a plan: downloads and verifies every file, takes an automatic
    /// snapshot and only then changes the instance. A failure restores the
    /// snapshot; after a crash the next recovery does. A plan with problems is
    /// refused unless `ignore_problems` is set, and so are mods that by their files
    /// do not accept the versions of each other.
    ///
    /// Settings that name a renamed resource pack or shader follow it. The game
    /// writes them too, so packs are not upgraded while it runs.
    pub async fn apply_upgrade(
        &self,
        plan: &UpgradePlan,
        ignore_problems: bool,
        on_event: impl Fn(UpgradeEvent) + Send + Sync,
    ) -> Result<UpgradeReport, UpgradeError> {
        if plan.server.is_some() {
            return Err(UpgradeError::ServerPlan);
        }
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
        let dir = folder(&instance.dir, plan.kind)?;
        let check_running = || {
            if plan.kind != UpgradeKind::Mods && running(&instance.dir) {
                return Err(UpgradeError::Running(plan.instance.clone()));
            }
            Ok(())
        };
        check_running()?;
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
        #[cfg(all(feature = "resman-mods", feature = "curseforge"))]
        let files = compat::without_repeated(&instance, &dir, plan, files, ignore_problems)?;

        #[cfg(feature = "resman-mods")]
        if plan.kind == UpgradeKind::Mods && !ignore_problems {
            let new = files
                .iter()
                .map(|f| (f.old.as_deref(), f.name.as_str(), &*f.staged));
            let problems = compat::problems(&instance, &dir, plan, new)?;
            if !problems.is_empty() {
                return Err(UpgradeError::Blocked(problems));
            }
        }

        // Fails before anything changes: a stale plan or an unreadable lock
        check_running()?;
        check_unchanged(&dir, plan)?;
        let renames = plan
            .upgrades
            .iter()
            .map(|u| (u.file.as_str(), u.new_file.as_str()));
        let references = References::find(&instance.dir, &dir, plan.kind, renames)?;
        #[cfg(feature = "resman-mods")]
        let lock = lock::read(&dir, plan.kind)?;

        let label = if plan.upgrades.is_empty() {
            "before mod install".to_string()
        } else {
            format!("before {} upgrade", plan.kind)
        };
        let result = locked.transaction(&label, &[], &forward, || {
            references.update()?;
            swap(&dir, &files, &on_event)?;
            #[cfg(feature = "resman-mods")]
            if let Some(lock) = lock {
                let files = files
                    .iter()
                    .map(|f| (f.old.as_deref(), Some((f.name.as_str(), f.sha1.as_str()))));
                lock::update(lock, &dir, files)?;
            }
            Ok(())
        });
        match result {
            Ok(((), snapshot)) => Ok(UpgradeReport {
                upgraded: plan.upgrades.len(),
                added: files.len() - plan.upgrades.len(),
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
