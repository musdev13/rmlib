//! Making a world out of a folder or a zip file, unpacked beside the others first.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::archive::{self, MAX_BYTES, MAX_DEPTH, MAX_ENTRIES, SESSION_LOCK, Tree};
use super::backup::{Worlds, check_name};
use super::error::WorldError;
use super::in_use::in_use;
use super::progress::Work;
use super::recover::{Held, SAVES_LOCK, STAGING, busy};
use crate::core::disk::check_space;
use crate::core::rename::rename_dir;
use crate::extra::dir_name;
use crate::extra::resman::world_root;

#[cfg(feature = "server")]
use super::backup::{BackupInfo, BackupOptions, BackupReason};
#[cfg(feature = "server")]
use super::recover::{Journal, Part};
#[cfg(feature = "server")]
use super::restore::{rename, replaceable, swap};

/// The Nether and the End: what Bukkit adds to the name of a world, where that is
/// unpacked, and their folder.
const DIMENSIONS: [(&str, &str, &str); 2] = [
    ("_nether", "nether", "DIM-1"),
    ("_the_end", "the_end", "DIM1"),
];

/// What [`Worlds::import`] made.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImportedWorld {
    /// The folder name in `saves`.
    pub name: String,
    pub path: PathBuf,
    /// Links and special files of a folder, which were not copied.
    pub skipped: Vec<PathBuf>,
}

/// A copy of a world in `saves`, out of the way: `world`, and `nether` and `the_end`
/// for what was beside it.
pub(crate) struct StagedWorld {
    dir: tempfile::TempDir,
    name: String,
    pub(crate) skipped: Vec<PathBuf>,
    // Keeps `recover` of another process off the folder
    _busy: Option<Held>,
}

impl StagedWorld {
    pub(crate) fn world(&self) -> PathBuf {
        self.dir.path().join("world")
    }

    /// Moves what was beside the world into it, as the game and most servers have it.
    pub(crate) fn merge_dimensions(&self) -> Result<(), WorldError> {
        for (_, part, dimension) in DIMENSIONS {
            let beside = self.dir.path().join(part);
            let from = beside.join(dimension);
            let into = self.world().join(dimension);
            // What is beside it is what a Bukkit server used, unless it is empty
            if from.is_dir() && (has_chunks(&from) || !into.exists()) {
                if into.exists() {
                    std::fs::remove_dir_all(&into).map_err(WorldError::io(&into))?;
                }
                rename_dir(&from, &into).map_err(WorldError::io(&from))?;
            }
            if beside.exists() {
                std::fs::remove_dir_all(&beside).map_err(WorldError::io(&beside))?;
            }
        }
        Ok(())
    }

    /// Moves the Nether and the End beside the world, as Bukkit had them before 26.1.
    #[cfg(feature = "server")]
    pub(crate) fn split_dimensions(&self) -> Result<(), WorldError> {
        for (_, part, dimension) in DIMENSIONS {
            let beside = self.dir.path().join(part);
            let into = beside.join(dimension);
            let from = self.world().join(dimension);
            if !from.is_dir() || has_chunks(&into) {
                continue;
            }
            std::fs::create_dir_all(&beside).map_err(WorldError::io(&beside))?;
            if into.exists() {
                std::fs::remove_dir_all(&into).map_err(WorldError::io(&into))?;
            }
            rename_dir(&from, &into).map_err(WorldError::io(&from))?;
            let level = beside.join("level.dat");
            if !level.exists() {
                std::fs::copy(self.world().join("level.dat"), &level)
                    .map_err(WorldError::io(&level))?;
            }
        }
        Ok(())
    }
}

fn has_chunks(dimension: &Path) -> bool {
    let files = std::fs::read_dir(dimension.join("region"));
    files.is_ok_and(|mut files| files.next().is_some())
}

/// A name for a new world, as close to `wanted` as a folder can be called.
fn folder_name(wanted: &str) -> String {
    let clean: String = wanted
        .chars()
        .map(
            |c| match c.is_control() || dir_name::FORBIDDEN.contains(&c) {
                true => '_',
                false => c,
            },
        )
        // Room for " (2)"
        .take(dir_name::MAX_CHARS - 6)
        .collect();
    let clean = clean.replace("..", "_");
    let clean = clean.trim_start_matches(['.', '-', ' ']);
    let clean = clean.trim_end_matches(['.', ' ']);
    match dir_name::problem(clean) {
        None => clean.to_string(),
        Some(_) => "World".to_string(),
    }
}

/// Why an entry of a zip cannot be unpacked.
fn unsafe_part(part: &str) -> bool {
    part.is_empty()
        || part == "."
        || part == ".."
        || part.contains(['\\', '\0'])
        || (cfg!(windows) && part.contains(':'))
}

/// Unpacks the world of a zip that is no backup, and gives the name of its folder.
fn unpack(path: &Path, into: &Path) -> Result<Option<String>, WorldError> {
    let not_a_world = || WorldError::NotAWorld(path.to_path_buf());
    let corrupt = |reason: String| WorldError::corrupt(path, reason);
    let file = File::open(path).map_err(WorldError::io(path))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| not_a_world())?;
    if zip.len() > MAX_ENTRIES {
        return Err(corrupt("too large".into()));
    }
    let names: Vec<String> = zip.file_names().flatten().map(String::from).collect();
    let root = world_root(names.iter().map(String::as_str)).ok_or_else(not_a_world)?;
    let folder = root.strip_suffix('/');
    let mut prefixes = vec![(root.clone(), "world")];
    if let Some(folder) = folder {
        for (suffix, part, _) in DIMENSIONS {
            prefixes.push((format!("{folder}{suffix}/"), part));
        }
    }
    let world = into.join("world");
    std::fs::create_dir(&world).map_err(WorldError::io(&world))?;
    let mut total = 0u64;
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(|e| corrupt(e.to_string()))?;
        let name = entry
            .name()
            .map_err(|e| corrupt(e.to_string()))?
            .into_owned();
        if entry.is_symlink() {
            return Err(corrupt(format!("{name:?} is a link")));
        }
        let whole = name.strip_suffix('/').unwrap_or(&name);
        if whole.split('/').any(unsafe_part) || whole.split('/').count() > MAX_DEPTH {
            return Err(corrupt(format!("unsafe path {name:?}")));
        }
        let Some((relative, part)) = prefixes
            .iter()
            .find_map(|(prefix, part)| Some((whole.strip_prefix(prefix)?, part)))
        else {
            continue;
        };
        if relative.is_empty() || relative == SESSION_LOCK {
            continue;
        }
        let target = into.join(part).join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&target).map_err(WorldError::io(&target))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(WorldError::io(parent))?;
        }
        let size = entry.size();
        total = total.saturating_add(size);
        if total > MAX_BYTES {
            return Err(corrupt("too large".into()));
        }
        let mut file = File::create_new(&target).map_err(WorldError::io(&target))?;
        // One byte more than declared shows a size that lies
        let written = std::io::copy(&mut entry.take(size + 1), &mut file)
            .map_err(|e| corrupt(format!("{name:?}: {e}")))?;
        if written != size {
            return Err(corrupt(format!("{name:?} has the wrong size")));
        }
    }
    Ok(folder.map(str::to_string))
}

fn stem(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

impl Worlds {
    /// Copies the world at `source`, a folder or a zip file of one, a backup too,
    /// into `saves`. No world is replaced: a `name` that is taken is refused, and
    /// without one the next free one is used, as `name (2)`.
    pub fn import(&self, source: &Path, name: Option<&str>) -> Result<ImportedWorld, WorldError> {
        if let Some(name) = name {
            if dir_name::problem(name).is_some() {
                return Err(WorldError::InvalidName(name.to_string()));
            }
            check_name(name)?;
            if self.taken(name)? {
                return Err(WorldError::Exists(name.to_string()));
            }
        }
        let staged = self.stage_import(source)?;
        staged.merge_dimensions()?;
        let name = match name {
            Some(name) => name.to_string(),
            None => {
                let wanted = folder_name(&staged.name);
                let mut name = wanted.clone();
                let mut number = 2;
                while self.taken(&name)? {
                    name = format!("{wanted} ({number})");
                    number += 1;
                }
                name
            }
        };
        let path = self.saves().join(&name);
        // Renaming onto an empty directory would replace it
        if self.taken(&name)? {
            return Err(WorldError::Exists(name));
        }
        rename_dir(&staged.world(), &path).map_err(WorldError::io(&path))?;
        Ok(ImportedWorld {
            name,
            path,
            skipped: staged.skipped,
        })
    }

    /// Upper and lower case count as the same.
    fn taken(&self, name: &str) -> Result<bool, WorldError> {
        let saves = self.saves();
        let entries = match std::fs::read_dir(&saves) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(WorldError::io(&saves)(e)),
        };
        let wanted = name.to_lowercase();
        for entry in entries {
            let entry = entry.map_err(WorldError::io(&saves))?;
            if entry.file_name().to_string_lossy().to_lowercase() == wanted {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn stage_import(&self, source: &Path) -> Result<StagedWorld, WorldError> {
        let metadata = source.metadata().map_err(WorldError::io(source))?;
        // Read before anything is made, which may be inside it
        let folder = match metadata.is_dir() {
            true => Some(read_folder(source)?),
            false => None,
        };
        let saves = self.saves();
        std::fs::create_dir_all(&saves).map_err(WorldError::io(&saves))?;
        let busy = busy(&saves.join(SAVES_LOCK));
        let dir = tempfile::Builder::new()
            .prefix(STAGING)
            .tempdir_in(&saves)
            .map_err(WorldError::io(&saves))?;
        let mut skipped = Vec::new();
        let name = match folder {
            Some(tree) => {
                check_space(&saves, tree.bytes()).map_err(WorldError::io(&saves))?;
                tree.copy_into(dir.path())?;
                if in_use(source) {
                    return Err(WorldError::InUse(stem(source)));
                }
                skipped = tree.skipped;
                // `.` has no name of its own
                let full = source.canonicalize().map_err(WorldError::io(source))?;
                let name = source.file_name().or_else(|| full.file_name());
                name.unwrap_or_default().to_string_lossy().into_owned()
            }
            None => {
                let backup = File::open(source)
                    .ok()
                    .and_then(|file| zip::ZipArchive::new(file).ok())
                    .is_some_and(|zip| zip.index_for_name(archive::MANIFEST).is_some());
                if backup {
                    archive::check(source, Some(dir.path()), &Work::silent())?.world
                } else {
                    unpack(source, dir.path())?.unwrap_or_else(|| stem(source))
                }
            }
        };
        if !dir.path().join("world/level.dat").is_file() {
            return Err(WorldError::NotAWorld(source.to_path_buf()));
        }
        Ok(StagedWorld {
            dir,
            name,
            skipped,
            _busy: busy,
        })
    }

    /// Puts the staged world in the place of `world`, with what is beside it. What
    /// is there is backed up first.
    #[cfg(feature = "server")]
    pub(crate) fn replace_with(
        &self,
        world: &str,
        staged: &StagedWorld,
        reason: BackupReason,
    ) -> Result<Option<BackupInfo>, WorldError> {
        check_name(world)?;
        let target = self.saves().join(world);
        let mut parts = vec![Part {
            suffix: String::new(),
            old: replaceable(&target)?,
            new: true,
        }];
        for (suffix, part, _) in DIMENSIONS.iter().filter(|_| self.siblings) {
            let part = Part {
                suffix: suffix.to_string(),
                old: replaceable(&archive::sibling(&target, suffix))?,
                new: staged.dir.path().join(part).is_dir(),
            };
            if part.old || part.new {
                parts.push(part);
            }
        }
        for part in parts.iter().filter(|part| part.old) {
            if in_use(&part.path(&target)) {
                return Err(WorldError::InUse(format!("{world}{}", part.suffix)));
            }
        }
        let exists = parts.iter().any(|part| part.old);
        let backup = if exists {
            let options = BackupOptions {
                reason,
                ..Default::default()
            };
            Some(self.backup_what_is_there(world, &options, &Work::silent())?)
        } else {
            None
        };
        if exists || parts.len() > 1 {
            let journal = Journal {
                world: world.to_string(),
                parts,
            };
            swap(&self.saves(), staged.dir.path(), &journal, &rename)?;
        } else {
            // Renaming onto an empty directory would replace it
            if target.symlink_metadata().is_ok() {
                return Err(WorldError::Exists(world.to_string()));
            }
            rename_dir(&staged.world(), &target).map_err(WorldError::io(&target))?;
        }
        Ok(backup)
    }
}

/// The files of a world folder, with those beside it if it is that of a server.
fn read_folder(source: &Path) -> Result<Tree, WorldError> {
    if !source.join("level.dat").is_file() {
        return Err(WorldError::NotAWorld(source.to_path_buf()));
    }
    let server = source
        .parent()
        .is_some_and(|dir| dir.join("server.properties").is_file());
    let beside = DIMENSIONS
        .iter()
        .filter(|_| server)
        .map(|(suffix, ..)| archive::sibling(source, suffix));
    if std::iter::once(source.to_path_buf())
        .chain(beside)
        .any(|folder| in_use(&folder))
    {
        return Err(WorldError::InUse(stem(source)));
    }
    Tree::read(source, server, false)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::super::BackupOptions;
    use super::*;

    fn write(dir: &Path, file: &str, text: &str) {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn zip(path: &Path, files: &[&str], link: Option<&str>) {
        let options = zip::write::SimpleFileOptions::default();
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        for file in files {
            zip.start_file(*file, options).unwrap();
            zip.write_all(b"x").unwrap();
        }
        if let Some(link) = link {
            zip.add_symlink(link, "/etc/passwd", options).unwrap();
        }
        zip.finish().unwrap();
    }

    fn entries(dir: &Path) -> Vec<String> {
        let entries = std::fs::read_dir(dir).unwrap();
        let mut names: Vec<String> = entries
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name != SAVES_LOCK)
            .collect();
        names.sort();
        names
    }

    #[test]
    fn folders_and_zips_become_new_worlds() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("My");
        for file in ["level.dat", "session.lock", "region/r.0.0.mca"] {
            write(&source, file, "x");
        }
        let worlds = Worlds::at(tmp.path().join("game"));
        let saves = tmp.path().join("game/saves");

        let made = worlds.import(&source, None).unwrap();
        assert_eq!(made.name, "My");
        assert!(made.path.join("region/r.0.0.mca").is_file());
        assert!(!made.path.join("session.lock").exists());
        assert_eq!(worlds.import(&source, None).unwrap().name, "My (2)");
        assert!(matches!(
            worlds.import(&source, Some("my")),
            Err(WorldError::Exists(_))
        ));
        assert!(matches!(
            worlds.import(&source, Some("../out")),
            Err(WorldError::InvalidName(_))
        ));

        let archive = tmp.path().join("a.zip");
        zip(&archive, &["W/level.dat", "W/session.lock", "readme"], None);
        let made = worlds.import(&archive, None).unwrap();
        assert_eq!(made.name, "W");
        assert_eq!(entries(&made.path), ["level.dat"]);
        zip(&archive, &["level.dat"], None);
        assert_eq!(worlds.import(&archive, None).unwrap().name, "a");

        // A server's world, with the Nether beside it
        let server = tmp.path().join("server");
        write(&server, "world/level.dat", "x");
        write(&server, "world_nether/DIM-1/region/r.0.0.mca", "n");
        let backup = Worlds::server(&server)
            .backup("world", &BackupOptions::default())
            .unwrap();
        let made = worlds.import(&backup.path, None).unwrap();
        assert_eq!(made.name, "world");
        assert!(made.path.join("DIM-1/region/r.0.0.mca").is_file());
        assert_eq!(entries(&saves), ["My", "My (2)", "W", "a", "world"]);
    }

    #[test]
    fn a_hostile_zip_leaves_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let worlds = Worlds::at(tmp.path().join("game"));
        let archive = tmp.path().join("evil.zip");
        for (files, link) in [
            (&["level.dat", "../out"][..], None),
            (&["W/level.dat", "W/../../out"][..], None),
            (&["level.dat", "/abs"][..], None),
            (&["level.dat"][..], Some("link")),
            (&["readme"][..], None),
        ] {
            zip(&archive, files, link);
            assert!(worlds.import(&archive, None).is_err(), "{files:?}");
            assert!(entries(&tmp.path().join("game/saves")).is_empty());
        }
        assert!(!tmp.path().join("out").exists());
    }
}
