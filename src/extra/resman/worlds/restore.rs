//! Putting a backup back: verified first, swapped in with renames.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::archive;
use super::backup::{BackupInfo, BackupOptions, BackupReason, Worlds, check_name};
use super::error::WorldError;
use super::in_use::in_use;
use super::progress::{Work, WorldProgress};
use super::recover::{ASIDE, JOURNAL, Journal, Part, SAVES_LOCK, STAGING, busy, discard};
use crate::core::cancellation::CancellationToken;
use crate::core::disk::check_space;
use crate::core::rename::rename_dir;
use crate::extra::dir_name;

#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct RestoreOptions {
    /// A backup id; by default the newest one that was not made by a restore.
    pub backup: Option<String>,
    /// Restore as another world.
    pub as_name: Option<String>,
    /// Replace an existing world. It is backed up first.
    pub replace: bool,
    /// Also when a running game has the world open.
    pub force: bool,
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Restored {
    /// The world that was written.
    pub world: String,
    pub path: PathBuf,
    pub from: BackupInfo,
    /// The backup of the world that was replaced.
    pub replaced: Option<BackupInfo>,
    /// Folders beside the world of a server, with its Nether or End, that the backup
    /// knows nothing of because an older version made it. They are as they were.
    pub untouched: Vec<PathBuf>,
}

pub(super) type Rename<'a> = &'a dyn Fn(&Path, &Path) -> io::Result<()>;

pub(super) fn rename(from: &Path, to: &Path) -> io::Result<()> {
    rename_dir(from, to)
}

impl Worlds {
    /// The backup [`Worlds::restore`] would use.
    pub fn find_backup(&self, world: &str, id: Option<&str>) -> Result<BackupInfo, WorldError> {
        self.backups(world)?
            .into_iter()
            .find(|b| match id {
                Some(id) => b.id == id,
                None => b.reason != BackupReason::Restore,
            })
            .ok_or_else(|| WorldError::BackupNotFound {
                world: world.to_string(),
                backup: id.map(str::to_string),
            })
    }

    pub fn restore(&self, world: &str, options: &RestoreOptions) -> Result<Restored, WorldError> {
        self.restore_by(world, options, &rename, &Work::silent())
    }

    /// [`Worlds::restore`] with progress and cancellation. It cannot be cancelled any
    /// more once it replaces the world.
    pub fn restore_with_cancel(
        &self,
        world: &str,
        options: &RestoreOptions,
        cancellation: &CancellationToken,
        on_progress: impl Fn(WorldProgress),
    ) -> Result<Restored, WorldError> {
        let work = Work::new(cancellation, &on_progress);
        self.restore_by(world, options, &rename, &work)
    }

    #[cfg(test)]
    fn restore_with(
        &self,
        world: &str,
        options: &RestoreOptions,
        rename: Rename<'_>,
    ) -> Result<Restored, WorldError> {
        self.restore_by(world, options, rename, &Work::silent())
    }

    fn restore_by(
        &self,
        world: &str,
        options: &RestoreOptions,
        rename: Rename<'_>,
        work: &Work<'_>,
    ) -> Result<Restored, WorldError> {
        check_name(world)?;
        let name = match &options.as_name {
            Some(new) => {
                if dir_name::problem(new).is_some() {
                    return Err(WorldError::InvalidName(new.clone()));
                }
                check_name(new)?;
                new.as_str()
            }
            None => world,
        };
        let from = self.find_backup(world, options.backup.as_deref())?;
        let saves = self.saves();
        let target = saves.join(name);
        let siblings = match self.siblings {
            true => archive::read_manifest(&from.path)?.siblings,
            false => None,
        };
        let mut parts = vec![Part {
            suffix: String::new(),
            old: replaceable(&target)?,
            new: true,
        }];
        let mut untouched = Vec::new();
        for (suffix, _) in archive::SIBLINGS.iter().filter(|_| self.siblings) {
            let path = archive::sibling(&target, suffix);
            let Some(known) = &siblings else {
                untouched.extend(path.is_dir().then_some(path));
                continue;
            };
            let part = Part {
                suffix: suffix.to_string(),
                old: replaceable(&path)?,
                new: known.iter().any(|sibling| sibling == suffix),
            };
            if part.old || part.new {
                parts.push(part);
            }
        }
        let exists = parts.iter().any(|part| part.old);
        for part in parts.iter().filter(|part| part.old) {
            let path = part.path(&target);
            let name = || format!("{name}{}", part.suffix);
            if !options.replace {
                return Err(WorldError::Exists(name()));
            }
            if !options.force && in_use(&path) {
                return Err(WorldError::InUse(name()));
            }
        }
        let unpacked = archive::unpacked_size(&from.path)?;
        let replaced = match exists {
            true => self.tree(&target)?.bytes(),
            false => 0,
        };
        work.expect(unpacked.saturating_add(replaced.saturating_mul(2)));
        // Only the unpacked world has a known size; the backup of the replaced one
        // is compressed
        check_space(&saves, unpacked).map_err(WorldError::io(&saves))?;
        std::fs::create_dir_all(&saves).map_err(WorldError::io(&saves))?;
        // Keeps `recover` of another process off the folders made here
        let _busy = busy(&saves.join(SAVES_LOCK));
        // In `saves`, so that the swap is a rename on one file system
        let staging = tempfile::Builder::new()
            .prefix(STAGING)
            .tempdir_in(&saves)
            .map_err(WorldError::io(&saves))?;
        // Checked and unpacked in one pass; nothing is touched if it fails
        archive::check(&from.path, Some(staging.path()), work)?;

        let replaced = if exists {
            let safety = BackupOptions {
                force: options.force,
                reason: BackupReason::Restore,
            };
            Some(self.backup_what_is_there(name, &safety, work)?)
        } else {
            None
        };
        if exists || parts.len() > 1 {
            let journal = Journal {
                world: name.to_string(),
                parts,
            };
            swap(&saves, staging.path(), &journal, rename)?;
        } else {
            // Renaming onto an empty directory would replace it
            if target.symlink_metadata().is_ok() {
                return Err(WorldError::Exists(name.to_string()));
            }
            let built = staging.path().join(archive::part(""));
            rename(&built, &target).map_err(WorldError::io(&target))?;
        }
        Ok(Restored {
            world: name.to_string(),
            path: target,
            from,
            replaced,
            untouched,
        })
    }
}

/// Whether there is a folder at `path`. Anything else there is not replaced.
pub(super) fn replaceable(path: &Path) -> Result<bool, WorldError> {
    match path.symlink_metadata() {
        Ok(m) if m.is_dir() => Ok(true),
        Ok(m) if m.is_symlink() => Err(WorldError::Symlink(path.to_path_buf())),
        Ok(_) => Err(WorldError::Exists(
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(WorldError::io(path)(e)),
    }
}

/// Moves all old folders away and all new ones to their places, or nothing. The world
/// goes first and comes last: while it is not there, the swap is not done, and
/// `recover` undoes it if this process is killed.
pub(super) fn swap(
    saves: &Path,
    staging: &Path,
    journal: &Journal,
    rename: Rename<'_>,
) -> Result<(), WorldError> {
    let target = saves.join(&journal.world);
    // Never removed by being dropped: between the renames it holds the world
    let aside = tempfile::Builder::new()
        .prefix(ASIDE)
        .tempdir_in(saves)
        .map_err(WorldError::io(saves))?
        .keep();
    let old = |part: &Part| part.path(&aside.join(&journal.world));
    let built = |part: &Part| staging.join(archive::part(&part.suffix));
    // One folder alone tells by itself what it is
    if journal.parts.len() > 1 {
        let path = aside.join(JOURNAL);
        let text = serde_json::to_string(journal).unwrap_or_default();
        // On disk before the first rename
        let written = File::create(&path).and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        });
        if let Err(e) = written {
            let _ = std::fs::remove_dir_all(&aside);
            return Err(WorldError::io(&path)(e));
        }
    }

    let (mut moved, mut placed) = (Vec::new(), Vec::new());
    let mut failed = None;
    for part in journal.parts.iter().filter(|part| part.old) {
        let path = part.path(&target);
        if let Err(e) = rename(&path, &old(part)) {
            failed = Some(WorldError::io(&path)(e));
            break;
        }
        moved.push(part);
    }
    for part in journal.parts.iter().rev().filter(|part| part.new) {
        if failed.is_some() {
            break;
        }
        let path = part.path(&target);
        // Renaming onto an empty directory would replace it
        if path.symlink_metadata().is_ok() {
            failed = Some(WorldError::Exists(journal.world.clone()));
        } else if let Err(e) = rename(&built(part), &path) {
            failed = Some(WorldError::io(&path)(e));
        } else {
            placed.push(part);
        }
    }
    let Some(error) = failed else {
        // All is in the safety backup; a failure leaves it for `recover`
        discard(&aside);
        return Ok(());
    };
    let back = placed
        .into_iter()
        .map(|part| (part.path(&target), built(part)));
    let back = back.chain(
        moved
            .into_iter()
            .rev()
            .map(|part| (old(part), part.path(&target))),
    );
    for (from, to) in back {
        if let Err(e) = rename(&from, &to) {
            return Err(WorldError::io(&from)(io::Error::new(
                e.kind(),
                format!("the world is left here, the next world command moves it back: {e}"),
            )));
        }
    }
    discard(&aside);
    Err(error)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    // Every rename of the swap fails in turn
    #[test]
    fn a_failed_swap_leaves_the_old_world() {
        for failing in [1, 2] {
            let tmp = tempfile::tempdir().unwrap();
            let world = tmp.path().join("saves/w");
            std::fs::create_dir_all(&world).unwrap();
            std::fs::write(world.join("level.dat"), "backed up").unwrap();
            let worlds = Worlds::at(tmp.path());
            worlds.backup("w", &BackupOptions::default()).unwrap();
            std::fs::write(world.join("level.dat"), "current").unwrap();

            let calls = Cell::new(0);
            let options = RestoreOptions {
                replace: true,
                ..Default::default()
            };
            let result = worlds.restore_with("w", &options, &|from, to| {
                calls.set(calls.get() + 1);
                if calls.get() == failing {
                    Err(io::Error::other("injected"))
                } else {
                    std::fs::rename(from, to)
                }
            });
            assert!(matches!(result, Err(WorldError::Io { .. })), "{result:?}");
            let text = std::fs::read_to_string(world.join("level.dat")).unwrap();
            assert_eq!(text, "current");
            assert_eq!(entries(&tmp.path().join("saves")), [".rml-lock", "w"]);
        }
    }

    // The process dies between the two renames of the swap
    #[test]
    fn a_kill_in_the_swap_window_is_recovered() {
        let tmp = tempfile::tempdir().unwrap();
        let saves = tmp.path().join("saves");
        let world = saves.join("w");
        std::fs::create_dir_all(&world).unwrap();
        std::fs::write(world.join("level.dat"), "backed up").unwrap();
        let worlds = Worlds::at(tmp.path());
        worlds.backup("w", &BackupOptions::default()).unwrap();
        std::fs::write(world.join("level.dat"), "current").unwrap();

        let calls = Cell::new(0);
        let options = RestoreOptions {
            replace: true,
            ..Default::default()
        };
        let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            worlds.restore_with("w", &options, &|from, to| {
                calls.set(calls.get() + 1);
                assert!(calls.get() < 2, "killed");
                std::fs::rename(from, to)
            })
        }));
        assert!(died.is_err() && !world.exists());
        // A killed process also leaves the unpacked copy
        std::fs::create_dir_all(saves.join(".rml-restore-abc123/world")).unwrap();

        let recovery = worlds.recover();
        assert_eq!(recovery.restored, ["w"]);
        assert!(recovery.kept.is_empty(), "{recovery:?}");
        let text = std::fs::read_to_string(world.join("level.dat")).unwrap();
        assert_eq!(text, "current");
        assert_eq!(entries(&saves), [".rml-lock", "w"]);
        assert!(worlds.recover().is_empty());
    }

    #[test]
    fn a_world_that_cannot_be_moved_back_is_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let world = tmp.path().join("saves/w");
        std::fs::create_dir_all(&world).unwrap();
        std::fs::write(world.join("level.dat"), "current").unwrap();
        let worlds = Worlds::at(tmp.path());
        worlds.backup("w", &BackupOptions::default()).unwrap();

        let calls = Cell::new(0);
        let options = RestoreOptions {
            replace: true,
            ..Default::default()
        };
        let error = worlds
            .restore_with("w", &options, &|from, to| {
                calls.set(calls.get() + 1);
                if calls.get() > 1 {
                    Err(io::Error::other("injected"))
                } else {
                    std::fs::rename(from, to)
                }
            })
            .unwrap_err();
        let WorldError::Io { path, .. } = error else {
            panic!("{error}")
        };
        assert_eq!(
            std::fs::read_to_string(path.join("level.dat")).unwrap(),
            "current"
        );
    }

    const PARTS: [&str; 3] = ["w", "w_nether", "w_the_end"];

    /// A server whose backup has the world and the Nether; now it has the End too.
    fn server() -> (tempfile::TempDir, Worlds) {
        let tmp = tempfile::tempdir().unwrap();
        let worlds = Worlds::server(tmp.path());
        write(tmp.path(), &PARTS[..2], "backed up");
        worlds.backup("w", &BackupOptions::default()).unwrap();
        write(tmp.path(), &PARTS, "current");
        (tmp, worlds)
    }

    fn write(dir: &Path, parts: &[&str], text: &str) {
        for part in parts {
            std::fs::create_dir_all(dir.join(part)).unwrap();
            std::fs::write(dir.join(part).join("level.dat"), text).unwrap();
        }
    }

    fn texts(dir: &Path) -> [Option<String>; 3] {
        PARTS.map(|part| std::fs::read_to_string(dir.join(part).join("level.dat")).ok())
    }

    fn replace() -> RestoreOptions {
        RestoreOptions {
            replace: true,
            ..Default::default()
        }
    }

    #[test]
    fn the_folders_beside_a_world_are_replaced_with_it() {
        let (tmp, worlds) = server();
        assert_eq!(worlds.names().unwrap(), ["w"]);
        let done = worlds.restore("w", &replace()).unwrap();
        assert!(done.untouched.is_empty());
        let old = Some("backed up".to_string());
        assert_eq!(texts(tmp.path()), [old.clone(), old, None]);
        // And back, by the backup of what was replaced
        let options = RestoreOptions {
            backup: Some(done.replaced.unwrap().id),
            ..replace()
        };
        worlds.restore("w", &options).unwrap();
        assert_eq!(texts(tmp.path()), [(); 3].map(|()| Some("current".into())));
        // Only what is beside it is left
        std::fs::remove_dir_all(tmp.path().join("w")).unwrap();
        let done = worlds.restore("w", &options).unwrap();
        assert!(done.replaced.is_some());
        assert_eq!(texts(tmp.path()), [(); 3].map(|()| Some("current".into())));
        assert!(worlds.recover().is_empty());
    }

    #[test]
    fn a_change_beside_the_world_is_a_change() {
        let (tmp, worlds) = server();
        let backup = || {
            let made = worlds.backup_if_changed("w", &BackupOptions::default());
            made.unwrap().is_some()
        };
        assert!(backup());
        assert!(!backup());
        write(tmp.path(), &PARTS[2..], "another");
        assert!(backup());
        assert!(!backup());
    }

    // As before the folders beside the world were looked for
    #[test]
    fn an_old_backup_leaves_what_it_does_not_know() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), &PARTS[..1], "backed up");
        let mut worlds = Worlds::server(tmp.path());
        worlds.siblings = false;
        let old = BackupOptions::default();
        worlds.backup("w", &old).unwrap();
        worlds.siblings = true;
        // Not seen as changed only because of the format
        assert!(worlds.backup_if_changed("w", &old).unwrap().is_none());
        write(tmp.path(), &PARTS[..2], "current");
        let done = worlds.restore("w", &replace()).unwrap();
        assert_eq!(done.untouched, [tmp.path().join("w_nether")]);
        let texts = texts(tmp.path()).map(|text| text.unwrap_or_default());
        assert_eq!(texts, ["backed up", "current", ""]);
    }

    // Its safety backup has the Nether too, which the swap leaves where it is
    #[test]
    fn a_kill_after_the_swap_of_an_old_backup_is_cleaned_up() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), &PARTS[..1], "backed up");
        let mut worlds = Worlds::server(tmp.path());
        worlds.siblings = false;
        worlds.backup("w", &BackupOptions::default()).unwrap();
        worlds.siblings = true;
        write(tmp.path(), &PARTS[..2], "current");
        let calls = Cell::new(0);
        let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            worlds.restore_with("w", &replace(), &|from, to| {
                std::fs::rename(from, to)?;
                calls.set(calls.get() + 1);
                assert!(calls.get() < 2, "killed");
                Ok(())
            })
        }));
        assert!(died.is_err());
        let recovery = worlds.recover();
        assert!(recovery.kept.is_empty(), "{recovery:?}");
        assert_eq!(
            entries(tmp.path()),
            [".rml-lock", "rml-backups", "w", "w_nether"]
        );
    }

    // Three folders go away and two come: every rename fails in turn, or is the
    // last thing the process did
    #[test]
    fn a_failed_or_killed_swap_of_several_is_undone() {
        for killed in [false, true] {
            for failing in 1..=5 {
                let (tmp, worlds) = server();
                let calls = Cell::new(0);
                let rename = |from: &Path, to: &Path| {
                    calls.set(calls.get() + 1);
                    if calls.get() == failing {
                        assert!(!killed, "killed");
                        return Err(io::Error::other("injected"));
                    }
                    std::fs::rename(from, to)
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    worlds.restore_with("w", &replace(), &rename)
                }));
                assert_eq!(result.is_err(), killed);
                assert!(result.is_err() || result.unwrap().is_err());
                let recovery = worlds.recover();
                assert!(recovery.kept.is_empty(), "{failing} {recovery:?}");
                assert_eq!(
                    texts(tmp.path()),
                    [(); 3].map(|()| Some("current".into())),
                    "{failing} {killed}"
                );
                assert_eq!(
                    entries(tmp.path()),
                    [".rml-lock", "rml-backups", "w", "w_nether", "w_the_end"]
                );
            }
        }
    }

    #[test]
    fn a_failure_to_undo_is_put_right_later() {
        let (tmp, worlds) = server();
        let calls = Cell::new(0);
        let rename = |from: &Path, to: &Path| {
            calls.set(calls.get() + 1);
            if calls.get() >= 5 {
                return Err(io::Error::other("injected"));
            }
            std::fs::rename(from, to)
        };
        assert!(worlds.restore_with("w", &replace(), &rename).is_err());
        assert!(!tmp.path().join("w").exists());
        assert_eq!(worlds.recover().restored, ["w"]);
        assert_eq!(texts(tmp.path()), [(); 3].map(|()| Some("current".into())));
    }
}
