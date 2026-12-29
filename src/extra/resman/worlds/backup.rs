//! Listing worlds, backing them up and rotating the backups.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::archive::{self, Manifest, Tree};
use super::error::WorldError;
use super::in_use::in_use;
use super::progress::{Work, WorldProgress};
use super::recover::{BACKUPS_LOCK, PARTIAL, busy};
use crate::core::cancellation::CancellationToken;
#[cfg(feature = "instances")]
use crate::extra::instances::Instance;

const BACKUPS: &str = "rml-backups/worlds";
/// Folders in `saves` made while restoring.
const HIDDEN: &str = ".rml-";

/// Why a backup was made.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum BackupReason {
    /// Asked for.
    #[default]
    Manual,
    /// Before the game started.
    Launch,
    /// Before a restore replaced the world.
    Restore,
    /// Before a server changed its version.
    Update,
    /// Before another world took the place of that of a server.
    Import,
    /// Made by a running server on its own, see
    /// `ServerConfig::backup_every_hours`.
    Scheduled,
}

impl BackupReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            BackupReason::Manual => "manual",
            BackupReason::Launch => "launch",
            BackupReason::Restore => "restore",
            BackupReason::Update => "update",
            BackupReason::Import => "import",
            BackupReason::Scheduled => "scheduled",
        }
    }
}

#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct BackupOptions {
    /// Back up a world that a running game has open.
    pub force: bool,
    pub reason: BackupReason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct WorldInfo {
    /// The folder name in `saves`.
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    /// When `level.dat` was last written.
    pub modified: Option<SystemTime>,
    pub in_use: bool,
    pub backups: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BackupInfo {
    /// `YYYYMMDD-HHMMSS` in UTC, with a suffix when taken.
    pub id: String,
    pub world: String,
    pub path: PathBuf,
    /// Size of the archive.
    pub size: u64,
    pub created: SystemTime,
    pub reason: BackupReason,
    /// Links and special files that are not in the backup; only set when it is made.
    pub skipped: Vec<PathBuf>,
}

/// The worlds of one game directory, or of one server.
#[derive(Debug, Clone)]
pub struct Worlds {
    dir: PathBuf,
    /// Where the world folders are.
    saves: PathBuf,
    /// Whether the Nether and the End of a world may be in folders beside it, as
    /// servers made from Bukkit have them. In a game they would be other worlds.
    pub(super) siblings: bool,
}

/// An existing world is named as its folder is: any one path component.
pub(super) fn check_name(name: &str) -> Result<(), WorldError> {
    let one_part = !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0'])
        && !(cfg!(windows) && name.contains(':'))
        && !name.starts_with(HIDDEN);
    if one_part {
        Ok(())
    } else {
        Err(WorldError::InvalidName(name.to_string()))
    }
}

/// `YYYYMMDD-HHMMSS` in UTC.
fn timestamp(seconds: u64) -> String {
    let (days, time) = (seconds / 86_400, seconds % 86_400);
    // Civil date from a day count, with years starting in March
    let z = days + 719_468;
    let era = z / 146_097;
    let day_of_era = z % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        time / 3600,
        time / 60 % 60,
        time % 60
    )
}

/// Sorted names of the directories in `dir`.
fn directories(dir: &Path) -> Result<Vec<String>, WorldError> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(WorldError::io(dir)(e)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(WorldError::io(dir))?;
        if let Ok(name) = entry.file_name().into_string()
            && check_name(&name).is_ok()
            && entry.path().is_dir()
        {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

impl Worlds {
    /// The worlds in `<game_dir>/saves`.
    pub fn at(game_dir: impl Into<PathBuf>) -> Self {
        let dir = game_dir.into();
        let saves = dir.join("saves");
        Self {
            dir,
            saves,
            siblings: false,
        }
    }

    /// The worlds of a server, which are folders of its directory. The backups are
    /// in the same place under it as for a game directory. What servers made from
    /// Bukkit keep in `<world>_nether` and `<world>_the_end` is part of the world.
    pub fn server(server_dir: impl Into<PathBuf>) -> Self {
        let dir = server_dir.into();
        Self {
            saves: dir.clone(),
            dir,
            siblings: true,
        }
    }

    #[cfg(feature = "instances")]
    pub fn of(instance: &Instance) -> Self {
        Self::at(&instance.dir)
    }

    pub(super) fn saves(&self) -> PathBuf {
        self.saves.clone()
    }

    pub(super) fn backups_root(&self) -> PathBuf {
        self.dir.join(BACKUPS)
    }

    /// Where the backups of `world` are kept.
    pub fn backup_dir(&self, world: &str) -> Result<PathBuf, WorldError> {
        check_name(world)?;
        Ok(self.dir.join(BACKUPS).join(world))
    }

    /// Sorted names of the folders in `saves` that hold a `level.dat`.
    pub fn names(&self) -> Result<Vec<String>, WorldError> {
        let saves = self.saves();
        let mut names = directories(&saves)?;
        names.retain(|name| {
            let world = saves.join(name);
            world.join("level.dat").is_file() || world.join("level.dat_old").is_file()
        });
        if self.siblings {
            let all = names.clone();
            names.retain(|name| {
                !archive::SIBLINGS.iter().any(|(suffix, _)| {
                    name.strip_suffix(suffix)
                        .is_some_and(|world| all.iter().any(|other| other == world))
                })
            });
        }
        Ok(names)
    }

    /// The world a running game has open, if its version locks worlds.
    pub fn opened(&self) -> Option<String> {
        let saves = self.saves();
        let locked = |name: &String| saves.join(name).join("session.lock");
        let mut names = directories(&saves).ok()?;
        // A game writes the file when it opens the world
        names.sort_by_cached_key(|name| {
            let written = std::fs::metadata(locked(name)).and_then(|m| m.modified());
            std::cmp::Reverse(written.ok())
        });
        names.into_iter().find(|name| in_use(&saves.join(name)))
    }

    /// Names of the worlds that have a folder of backups.
    pub fn backed_up_names(&self) -> Result<Vec<String>, WorldError> {
        directories(&self.dir.join(BACKUPS))
    }

    pub fn list(&self) -> Result<Vec<WorldInfo>, WorldError> {
        self.names()?
            .into_iter()
            .map(|name| {
                let path = self.saves().join(&name);
                Ok(WorldInfo {
                    size: self.tree(&path)?.bytes(),
                    modified: std::fs::metadata(path.join("level.dat"))
                        .and_then(|m| m.modified())
                        .ok(),
                    in_use: in_use(&path),
                    backups: self.backups(&name)?.len(),
                    name,
                    path,
                })
            })
            .collect()
    }

    /// Backups of `world`, newest first. Other files in the folder are not listed.
    pub fn backups(&self, world: &str) -> Result<Vec<BackupInfo>, WorldError> {
        let dir = self.backup_dir(world)?;
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(WorldError::io(&dir)(e)),
        };
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry.map_err(WorldError::io(&dir))?;
            let path = entry.path();
            let file_name = entry.file_name();
            let Some(id) = file_name.to_str().and_then(|n| n.strip_suffix(".zip")) else {
                continue;
            };
            // A link is not a backup of this tool
            let Ok(metadata) = path.symlink_metadata() else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            let Ok(manifest) = archive::read_manifest(&path) else {
                continue;
            };
            if manifest.world == world {
                found.push((
                    manifest.created_ms,
                    info(id, &path, metadata.len(), &manifest),
                ));
            }
        }
        found.sort_by(|a, b| (b.0, &b.1.id).cmp(&(a.0, &a.1.id)));
        Ok(found.into_iter().map(|(_, info)| info).collect())
    }

    pub(super) fn tree(&self, world: &Path) -> Result<Tree, WorldError> {
        Tree::read(world, self.siblings, false)
    }

    /// For a world that may be open.
    pub(super) fn exact_tree(&self, world: &Path) -> Result<Tree, WorldError> {
        Tree::read(world, self.siblings, true)
    }

    /// Changes with any change of the files of the world.
    #[cfg(feature = "server")]
    pub(crate) fn fingerprint(&self, world: &str) -> Result<String, WorldError> {
        Ok(self.exact_tree(&self.existing(world)?)?.fingerprint())
    }

    fn existing(&self, world: &str) -> Result<PathBuf, WorldError> {
        check_name(world)?;
        let path = self.saves().join(world);
        if path.is_dir() {
            Ok(path)
        } else {
            Err(WorldError::NotFound(world.to_string()))
        }
    }

    /// Writes a new archive and reads it back before it gets its name.
    pub fn backup(&self, world: &str, options: &BackupOptions) -> Result<BackupInfo, WorldError> {
        self.existing(world)?;
        self.backup_what_is_there(world, options, &Work::silent())
    }

    /// [`Worlds::backup`] with progress and cancellation.
    pub fn backup_with_cancel(
        &self,
        world: &str,
        options: &BackupOptions,
        cancellation: &CancellationToken,
        on_progress: impl Fn(WorldProgress),
    ) -> Result<BackupInfo, WorldError> {
        self.existing(world)?;
        self.backup_what_is_there(world, options, &Work::new(cancellation, &on_progress))
    }

    /// Also when the world is gone and only the folders beside it are left.
    pub(super) fn backup_what_is_there(
        &self,
        world: &str,
        options: &BackupOptions,
        work: &Work<'_>,
    ) -> Result<BackupInfo, WorldError> {
        let path = self.saves().join(world);
        if !options.force && in_use(&path) {
            return Err(WorldError::InUse(world.to_string()));
        }
        let gone = |e| match e {
            WorldError::Io { source, .. } if source.kind() == std::io::ErrorKind::NotFound => {
                WorldError::Changed(world.to_string())
            }
            e => e,
        };
        let tree = self.exact_tree(&path).map_err(gone)?;
        let dir = self.backup_dir(world)?;
        // No check of free space: the archive is smaller than the world by an unknown
        // amount, so a disk that is really full is told by the write
        work.expect(tree.bytes().saturating_mul(2));
        std::fs::create_dir_all(&dir).map_err(WorldError::io(&dir))?;
        // Keeps `recover` of another process off the partial file
        let _busy = busy(&self.backups_root().join(BACKUPS_LOCK));
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let manifest = Manifest::new(world, now.as_millis() as u64, options.reason, &tree);
        // Removed again unless it gets its name
        let mut partial = tempfile::Builder::new()
            .prefix(PARTIAL)
            .tempfile_in(&dir)
            .map_err(WorldError::io(&dir))?;
        let temp = partial.path().to_path_buf();
        archive::write(&tree, &manifest, partial.as_file_mut(), &temp, work).map_err(gone)?;
        partial
            .as_file()
            .sync_all()
            .map_err(WorldError::io(&temp))?;
        archive::check(&temp, None, work)?;
        if !options.force {
            if in_use(&path) {
                return Err(WorldError::InUse(world.to_string()));
            }
            let now = self.exact_tree(&path).map_err(gone)?;
            if now.fingerprint() != manifest.fingerprint {
                return Err(WorldError::Changed(world.to_string()));
            }
        }
        let size = partial
            .as_file()
            .metadata()
            .map_err(WorldError::io(&temp))?
            .len();
        work.check()?;
        let stamp = timestamp(now.as_secs());
        let mut number = 1u32;
        loop {
            let id = match number {
                1 => stamp.clone(),
                n => format!("{stamp}-{n}"),
            };
            let target = dir.join(format!("{id}.zip"));
            match partial.persist_noclobber(&target) {
                Ok(_) => {
                    let mut info = info(&id, &target, size, &manifest);
                    info.skipped = tree.skipped;
                    return Ok(info);
                }
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    partial = e.file;
                    number += 1;
                }
                Err(e) => return Err(WorldError::io(&target)(e.error)),
            }
        }
    }

    /// Like [`Worlds::backup`], but `None` when the newest backup holds this state.
    pub fn backup_if_changed(
        &self,
        world: &str,
        options: &BackupOptions,
    ) -> Result<Option<BackupInfo>, WorldError> {
        self.backup_if_changed_with_cancel(world, options, &CancellationToken::new(), |_| {})
    }

    /// [`Worlds::backup_if_changed`] with progress and cancellation.
    pub fn backup_if_changed_with_cancel(
        &self,
        world: &str,
        options: &BackupOptions,
        cancellation: &CancellationToken,
        on_progress: impl Fn(WorldProgress),
    ) -> Result<Option<BackupInfo>, WorldError> {
        let path = self.existing(world)?;
        // Archives were verified when made: reading them all back at every launch
        // would take as long as a backup. A truncated one is not listed
        if let Some(newest) = self.backups(world)?.first()
            && let Ok(manifest) = archive::read_manifest(&newest.path)
            && manifest.fingerprint == self.tree(&path)?.fingerprint()
        {
            return Ok(None);
        }
        self.backup_with_cancel(world, options, cancellation, on_progress)
            .map(Some)
    }

    /// Deletes all but the `keep` newest backups of `world` (at least one stays).
    /// With `reason` only backups made for that reason are counted and deleted.
    pub fn rotate(
        &self,
        world: &str,
        keep: u32,
        reason: Option<BackupReason>,
    ) -> Result<Vec<PathBuf>, WorldError> {
        let mut removed = Vec::new();
        for old in self
            .backups(world)?
            .into_iter()
            .filter(|b| reason.is_none_or(|r| b.reason == r))
            .skip(keep.max(1) as usize)
        {
            std::fs::remove_file(&old.path).map_err(WorldError::io(&old.path))?;
            removed.push(old.path);
        }
        Ok(removed)
    }

    /// Deletes the backups older than `age`, also the last one.
    pub fn remove_older(
        &self,
        world: &str,
        age: Duration,
        reason: Option<BackupReason>,
    ) -> Result<Vec<PathBuf>, WorldError> {
        let mut removed = Vec::new();
        for old in self.backups(world)?.into_iter().filter(|b| {
            reason.is_none_or(|r| b.reason == r) && b.created.elapsed().is_ok_and(|e| e > age)
        }) {
            std::fs::remove_file(&old.path).map_err(WorldError::io(&old.path))?;
            removed.push(old.path);
        }
        Ok(removed)
    }
}

fn info(id: &str, path: &Path, size: u64, manifest: &Manifest) -> BackupInfo {
    BackupInfo {
        id: id.to_string(),
        world: manifest.world.clone(),
        path: path.to_path_buf(),
        size,
        created: UNIX_EPOCH + Duration::from_millis(manifest.created_ms),
        reason: manifest.reason,
        skipped: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::timestamp;

    #[test]
    fn timestamps_are_utc_dates() {
        assert_eq!(timestamp(0), "19700101-000000");
        assert_eq!(timestamp(951_782_400), "20000229-000000");
        assert_eq!(timestamp(1_798_761_599), "20261231-235959");
    }
}
