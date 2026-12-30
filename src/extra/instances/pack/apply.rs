//! Getting every file aside, then swapping them in under a snapshot.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::dto::{PackEvent, PackPlan, PackReport, Source};
use super::error::PackError;
use super::follow::Follow;
use super::record::Archive;
#[cfg(feature = "resman-worlds")]
use crate::core::cancellation::CancellationToken;
use crate::core::disk::check_space;
use crate::core::download::Policy;
#[cfg(feature = "curseforge")]
use crate::extra::instances::curseforge::download_error;
use crate::extra::instances::playtime::running;
use crate::extra::instances::snapshot::{
    Locked, PACK_FILE, STAGING_PREFIX, TransactionError, locate, remove_leftovers,
};
use crate::extra::instances::store::write_config;
use crate::extra::instances::{Instance, Instances, SnapshotError};
use crate::extra::modrinth::hash::sha1_file;
use crate::extra::modrinth::{PackJob, download_pack};
#[cfg(feature = "resman-worlds")]
use crate::extra::resman::worlds::{BackupInfo, BackupOptions, BackupReason, Worlds};

#[cfg(feature = "resman-worlds")]
const KEEP_WORLDS: u32 = 2;

type Events<'a> = &'a (dyn Fn(PackEvent) + Send + Sync);

fn check_unchanged(dir: &Path, plan: &PackPlan) -> Result<(), PackError> {
    if std::fs::read(dir.join(PACK_FILE)).ok().as_deref() != Some(plan.seen.as_slice()) {
        return Err(PackError::Changed(PACK_FILE.to_string()));
    }
    let mut removed = HashSet::new();
    for (path, sha1) in plan.actions.iter().flat_map(|a| &a.remove) {
        removed.insert(path);
        let real = dir.join(path);
        if real.is_symlink() || !sha1_file(&real).is_ok_and(|now| now == *sha1) {
            return Err(PackError::Changed(path.clone()));
        }
    }
    let new = plan.actions.iter().filter_map(|a| a.put.as_ref());
    for (path, _) in new {
        if !removed.contains(path) && dir.join(path).symlink_metadata().is_ok() {
            return Err(PackError::Changed(path.clone()));
        }
    }
    Ok(())
}

/// Every new file with where it is now and where it goes.
async fn stage(
    plan: &PackPlan,
    staging: &Path,
    on_event: Events<'_>,
) -> Result<Vec<(PathBuf, String)>, PackError> {
    let new: Vec<&(String, Source)> = plan.actions.iter().filter_map(|a| a.put.as_ref()).collect();
    let mut archive = match &plan.archive {
        Some(path) if new.iter().any(|(_, s)| matches!(s, Source::Archive { .. })) => {
            Some(Archive::open(path)?)
        }
        _ => None,
    };
    let entry = |archive: &Option<Archive>, path: &str| {
        let entries = archive.as_ref().map(|archive| &archive.entries);
        entries.and_then(|entries| entries.get(path).copied())
    };
    let inside = new.iter().filter_map(|(_, source)| match source {
        Source::Archive { path, .. } => entry(&archive, path).map(|(_, size)| size),
        Source::Here { from, .. } => from.metadata().ok().map(|m| m.len()),
        Source::Download(_) => None,
    });
    let size = inside.fold(plan.download, u64::saturating_add);
    check_space(staging, size).map_err(PackError::io(staging))?;

    let mut jobs = Vec::new();
    let mut staged = Vec::new();
    for (number, (target, source)) in new.into_iter().enumerate() {
        let place = staging.join(number.to_string());
        match source {
            Source::Download(file) => jobs.push(PackJob::new(file.clone(), place.clone())),
            Source::Archive { path, sha1 } => {
                let changed = || PackError::Changed(path.clone());
                let (index, _) = entry(&archive, path).ok_or_else(changed)?;
                let archive = archive.as_mut().ok_or_else(changed)?;
                let temp = archive.pack.extract(index, staging)?;
                // The archive itself may have been replaced since the plan
                if sha1_file(&temp)? != *sha1 {
                    return Err(changed());
                }
                temp.persist(&place)
                    .map_err(|e| PackError::io(&place)(e.error))?;
            }
            Source::Here { from, sha1 } => {
                let mut original = std::fs::File::open(from).map_err(PackError::io(from))?;
                let copied = std::fs::File::create(&place)
                    .and_then(|mut copy| std::io::copy(&mut original, &mut copy));
                copied.map_err(PackError::io(&place))?;
                if !sha1_file(&place)?.eq_ignore_ascii_case(sha1) {
                    return Err(PackError::Changed(from.display().to_string()));
                }
            }
        }
        staged.push((place, target.clone()));
    }
    let progress = |done, total| on_event(PackEvent::Downloading { done, total });
    #[cfg(feature = "curseforge")]
    if let Some(client) = &plan.curseforge {
        download_pack(jobs, &client.policy(), &progress)
            .await
            .map_err(download_error::<PackError>)?;
        return Ok(staged);
    }
    download_pack(jobs, &Policy::default(), &progress).await?;
    Ok(staged)
}

fn swap(
    dir: &Path,
    plan: &PackPlan,
    staged: &[(PathBuf, String)],
    on_event: Events<'_>,
) -> Result<(), PackError> {
    for (path, _) in plan.actions.iter().flat_map(|action| &action.remove) {
        let real = locate(dir, path, false)?;
        std::fs::remove_file(&real).map_err(PackError::io(&real))?;
    }
    for (place, path) in staged {
        on_event(PackEvent::Installing(path.clone()));
        let real = locate(dir, path, true)?;
        std::fs::rename(place, &real).map_err(PackError::io(&real))?;
    }
    Ok(())
}

fn write_settings(instance: &Instance, plan: &PackPlan) -> Result<(), PackError> {
    let mut config = instance.config.clone();
    if let Some(wanted) = &plan.settings {
        config.clear_loader();
        config.version_id = wanted.version_id.clone();
        config.fabric = wanted.fabric.clone();
        config.quilt = wanted.quilt.clone();
        config.neoforge = wanted.neoforge.clone();
        config.forge = wanted.forge.clone();
    }
    Ok(write_config(&instance.dir, &config, Some(&plan.to))?)
}

#[cfg(feature = "resman-worlds")]
struct CancelOnDrop(CancellationToken);

#[cfg(feature = "resman-worlds")]
impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

#[cfg(feature = "resman-worlds")]
async fn back_up_worlds(dir: &Path, on_event: Events<'_>) -> Result<Vec<BackupInfo>, PackError> {
    let worlds = Worlds::at(dir);
    worlds.recover();
    let options = BackupOptions {
        reason: BackupReason::Update,
        ..Default::default()
    };
    let mut made = Vec::new();
    for world in worlds.names().map_err(PackError::World)? {
        on_event(PackEvent::BackingUpWorld(world.clone()));
        let (worlds, options) = (worlds.clone(), options.clone());
        // Dropping the update cancels the backup too
        let running = CancelOnDrop(CancellationToken::new());
        let cancellation = running.0.clone();
        let (sender, mut progress) = tokio::sync::mpsc::unbounded_channel();
        let mut backup = tokio::task::spawn_blocking(move || {
            let tell = |progress| {
                let _ = sender.send(progress);
            };
            let newest = worlds.backups(&world)?.into_iter().next();
            // One made at a launch is soon deleted by the next ones
            if newest.is_some_and(|newest| newest.reason == BackupReason::Launch) {
                let backup = worlds.backup_with_cancel(&world, &options, &cancellation, tell);
                return backup.map(Some);
            }
            worlds.backup_if_changed_with_cancel(&world, &options, &cancellation, tell)
        });
        let backup = loop {
            tokio::select! {
                biased;
                Some(progress) = progress.recv() => on_event(PackEvent::WorldBackup(progress)),
                backup = &mut backup => break backup,
            }
        };
        let backup = backup.map_err(|e| PackError::io(dir)(std::io::Error::other(e)))?;
        made.extend(backup.map_err(PackError::World)?);
    }
    Ok(made)
}

impl Instances {
    /// Gets every file, backs up the worlds for an update, takes a snapshot and only then
    /// changes the instance. A failure restores the snapshot. A rollback does not bring
    /// back the worlds.
    pub async fn apply_pack(
        &self,
        plan: &PackPlan,
        on_event: impl Fn(PackEvent) + Send + Sync,
    ) -> Result<PackReport, PackError> {
        let mut report = PackReport {
            added: plan.added.len(),
            updated: plan.updated.len(),
            removed: plan.removed.len(),
            #[cfg(feature = "resman-worlds")]
            worlds: Vec::new(),
            snapshot: None,
        };
        if plan.is_empty() {
            return Ok(report);
        }
        let instance = self.get(&plan.instance)?;
        let dir = &instance.dir;
        let check_running = || match running(dir) {
            true => Err(PackError::Running(plan.instance.clone())),
            false => Ok(()),
        };
        check_running()?;
        let snapshots = self.snapshots(&plan.instance)?;
        let locked: Locked<'_> = snapshots.lock()?;
        let forward = |event| on_event(PackEvent::Snapshot(event));
        locked.recover(&forward)?;
        check_unchanged(dir, plan)?;

        let store = dir.join(".rml");
        remove_leftovers(&store);
        let staging = tempfile::Builder::new()
            .prefix(STAGING_PREFIX)
            .tempdir_in(&store)
            .map_err(PackError::io(&store))?;
        let staged = stage(plan, staging.path(), &on_event).await?;

        if plan.backup_worlds {
            #[cfg(feature = "resman-worlds")]
            {
                report.worlds = back_up_worlds(dir, &on_event).await?;
            }
            #[cfg(not(feature = "resman-worlds"))]
            if dir
                .join("saves")
                .read_dir()
                .is_ok_and(|mut d| d.next().is_some())
            {
                return Err(PackError::NoWorldBackup);
            }
        }
        // It took a while
        check_running()?;
        check_unchanged(dir, plan)?;
        let mut follow = Follow::find(dir, plan)?;

        let label = match plan.repair {
            false => "before pack update",
            true => "before pack repair",
        };
        // The new pack can have the name of a file of the player: a way back needs it too
        let listed = plan.record.iter().flat_map(|record| record.paths());
        let changed = plan.actions.iter().flat_map(|action| {
            let removed = action.remove.iter().map(|(path, _)| path);
            removed.chain(action.put.as_ref().map(|(path, _)| path))
        });
        let touched: Vec<String> = listed.chain(changed).cloned().collect();
        let result = locked.transaction(label, &touched, &forward, || {
            // The snapshot took a while too; nothing is changed yet
            check_running()?;
            // First, so that a way back knows the new files
            if let Some(record) = &plan.record {
                record.write(dir)?;
            }
            follow.settings()?;
            swap(dir, plan, &staged, &on_event)?;
            follow.lock(dir, plan)?;
            if let Some(record) = &plan.record {
                // They may have changed during the download
                write_settings(&self.get(&plan.instance)?, plan)?;
                let mut noted = record.clone();
                let instance = self.get(&plan.instance)?;
                noted.note_mods(dir, instance.loader().map(|(l, _)| l));
                if noted != *record {
                    noted.write(dir)?;
                }
            }
            Ok(())
        });
        match result {
            Ok(((), snapshot)) => {
                #[cfg(feature = "resman-worlds")]
                for backup in &report.worlds {
                    let reason = Some(BackupReason::Update);
                    let _ = Worlds::at(dir).rotate(&backup.world, KEEP_WORLDS, reason);
                }
                report.snapshot = Some(snapshot);
                Ok(report)
            }
            Err(TransactionError::Before(e)) => Err(e.into()),
            // Refused before the first change
            Err(TransactionError::Change(e @ PackError::Running(_))) => Err(e),
            Err(TransactionError::Change(e)) => Err(PackError::RolledBack(Box::new(e))),
            Err(TransactionError::Unrestored {
                cause,
                restore,
                snapshot,
            }) => Err(PackError::Snapshot(SnapshotError::Unrestored {
                cause: format!("{cause}"),
                restore: Box::new(restore),
                snapshot,
            })),
        }
    }
}
