//! Putting a backup back: verified first, swapped in with renames.

use std::io;
use std::path::{Path, PathBuf};

use super::archive;
use super::backup::{BackupInfo, BackupOptions, BackupReason, Worlds, check_name};
use super::error::WorldError;
use super::in_use::in_use;
use crate::extra::instances::validate_name;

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
}

type Rename<'a> = &'a dyn Fn(&Path, &Path) -> io::Result<()>;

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
        self.restore_with(world, options, &|from, to| std::fs::rename(from, to))
    }

    fn restore_with(
        &self,
        world: &str,
        options: &RestoreOptions,
        rename: Rename<'_>,
    ) -> Result<Restored, WorldError> {
        check_name(world)?;
        let name = match &options.as_name {
            Some(new) => {
                validate_name(new).map_err(|_| WorldError::InvalidName(new.clone()))?;
                check_name(new)?;
                new.as_str()
            }
            None => world,
        };
        let from = self.find_backup(world, options.backup.as_deref())?;
        let saves = self.saves();
        let target = saves.join(name);
        let exists = match target.symlink_metadata() {
            Ok(m) if m.is_dir() => true,
            Ok(m) if m.is_symlink() => return Err(WorldError::Symlink(target)),
            Ok(_) => return Err(WorldError::Exists(name.to_string())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(WorldError::io(&target)(e)),
        };
        if exists {
            if !options.replace {
                return Err(WorldError::Exists(name.to_string()));
            }
            if !options.force && in_use(&target) {
                return Err(WorldError::InUse(name.to_string()));
            }
        }
        std::fs::create_dir_all(&saves).map_err(WorldError::io(&saves))?;
        // In `saves`, so that the swap is a rename on one file system
        let staging = tempfile::Builder::new()
            .prefix(".rml-restore-")
            .tempdir_in(&saves)
            .map_err(WorldError::io(&saves))?;
        let built = staging.path().join("world");
        std::fs::create_dir(&built).map_err(WorldError::io(&built))?;
        // Checked and unpacked in one pass; nothing is touched if it fails
        archive::check(&from.path, Some(&built))?;

        let replaced = if exists {
            let safety = BackupOptions {
                force: options.force,
                reason: BackupReason::Restore,
            };
            Some(self.backup(name, &safety)?)
        } else {
            None
        };
        if exists {
            let aside = tempfile::Builder::new()
                .prefix(".rml-old-")
                .tempdir_in(&saves)
                .map_err(WorldError::io(&saves))?;
            let old = aside.path().join(name);
            rename(&target, &old).map_err(WorldError::io(&target))?;
            if let Err(error) = rename(&built, &target) {
                return Err(match rename(&old, &target) {
                    Ok(()) => WorldError::io(&target)(error),
                    Err(e) => {
                        // Never removed: this is the world
                        let _ = aside.keep();
                        WorldError::io(&old)(io::Error::new(
                            e.kind(),
                            format!("the world is left here, move it back by hand: {e}"),
                        ))
                    }
                });
            }
        } else {
            // Renaming onto an empty directory would replace it
            if target.symlink_metadata().is_ok() {
                return Err(WorldError::Exists(name.to_string()));
            }
            rename(&built, &target).map_err(WorldError::io(&target))?;
        }
        Ok(Restored {
            world: name.to_string(),
            path: target,
            from,
            replaced,
        })
    }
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
            assert_eq!(entries(&tmp.path().join("saves")), ["w"]);
        }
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
}
