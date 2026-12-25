//! The data packs of a server's world: zip files and folders in `datapacks`. A
//! disabled zip file ends in `.disabled`. A running server notices changes after
//! `reload`.

use std::path::{Path, PathBuf};

use super::error::ServerError;
use super::store::Server;

const DISABLED: &str = ".disabled";

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Datapack {
    /// The file or folder name without `.disabled`.
    pub name: String,
    pub path: PathBuf,
    pub enabled: bool,
    pub folder: bool,
}

fn refused(text: impl Into<String>) -> ServerError {
    ServerError::Refused(text.into())
}

impl Server {
    /// Refuses a version that has no data packs: before 1.13.
    pub fn check_datapacks(&self) -> Result<(), ServerError> {
        // 17w43a, the first snapshot with them; unknown is taken for new
        match self.installed_release_time() {
            Some(time) if time.as_str() < "2017-10-25" => Err(refused(format!(
                "Minecraft {} has no data packs: they came with 1.13",
                self.config.version_id
            ))),
            _ => Ok(()),
        }
    }

    pub fn datapacks_dir(&self) -> Result<PathBuf, ServerError> {
        Ok(self.world()?.join("datapacks"))
    }

    /// Sorted by name.
    pub fn datapacks(&self) -> Result<Vec<Datapack>, ServerError> {
        let dir = self.datapacks_dir()?;
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(ServerError::io(&dir)(e)),
        };
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry.map_err(ServerError::io(&dir))?;
            let path = entry.path();
            let file = entry.file_name().to_string_lossy().into_owned();
            let folder = path.is_dir();
            let name = match file.strip_suffix(DISABLED) {
                Some(name) if !folder => name,
                _ => &file,
            };
            if name.starts_with('.') || !(folder || name.ends_with(".zip")) {
                continue;
            }
            found.push(Datapack {
                name: name.to_string(),
                enabled: name == file,
                folder,
                path,
            });
        }
        found.sort_by(|a, b| (&a.name, b.enabled).cmp(&(&b.name, a.enabled)));
        Ok(found)
    }

    /// The pack called `name`, with or without `.zip`; `name.zip.disabled` is the
    /// disabled one of two.
    fn datapack(&self, name: &str) -> Result<Datapack, ServerError> {
        let all = self.datapacks()?;
        let is = |pack: &Datapack, name: &str| {
            pack.name == name || pack.name.strip_suffix(".zip") == Some(name)
        };
        let found = match name.strip_suffix(DISABLED) {
            Some(name) => all.into_iter().find(|p| !p.enabled && is(p, name)),
            None => all.into_iter().find(|p| is(p, name)),
        };
        found.ok_or_else(|| refused(format!("no data pack {name:?}")))
    }

    /// Copies a zip file with a `pack.mcmeta` into the world.
    pub fn add_datapack(&self, file: &Path) -> Result<Datapack, ServerError> {
        self.check_datapacks()?;
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if !name.ends_with(".zip") || name.starts_with('.') {
            return Err(refused("a data pack file is a .zip"));
        }
        let source = std::fs::File::open(file).map_err(ServerError::io(file))?;
        let is_pack = zip::ZipArchive::new(source)
            .is_ok_and(|zip| zip.index_for_name("pack.mcmeta").is_some());
        if !is_pack {
            return Err(refused(format!(
                "{} is not a data pack: a zip file with pack.mcmeta at its top",
                file.display()
            )));
        }
        let dir = self.datapacks_dir()?;
        std::fs::create_dir_all(&dir).map_err(ServerError::io(&dir))?;
        let target = dir.join(name);
        let temp = tempfile::Builder::new()
            .prefix(".rml-tmp-")
            .tempfile_in(&dir)
            .map_err(ServerError::io(&dir))?;
        std::fs::copy(file, temp.path()).map_err(ServerError::io(file))?;
        temp.persist_noclobber(&target).map_err(|e| {
            if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                refused(format!("{name} is there already: remove it first"))
            } else {
                ServerError::io(&target)(e.error)
            }
        })?;
        Ok(Datapack {
            name: name.to_string(),
            path: target,
            enabled: true,
            folder: false,
        })
    }

    pub fn set_datapack(&self, name: &str, enabled: bool) -> Result<(), ServerError> {
        self.check_datapacks()?;
        let pack = self.datapack(name)?;
        if pack.enabled == enabled {
            return Ok(());
        }
        if pack.folder {
            // The game loads a folder whatever it is called
            return Err(refused(format!(
                "{} is a folder, which cannot be disabled by renaming: move it away or delete it",
                pack.name
            )));
        }
        let file = if enabled {
            pack.name.clone()
        } else {
            format!("{}{DISABLED}", pack.name)
        };
        let target = pack.path.with_file_name(file);
        // Renaming would replace the other one
        if target.symlink_metadata().is_ok() {
            return Err(refused(format!("{} is there already", target.display())));
        }
        std::fs::rename(&pack.path, &target).map_err(ServerError::io(&pack.path))
    }

    /// Deletes the file or folder.
    pub fn remove_datapack(&self, name: &str) -> Result<(), ServerError> {
        let pack = self.datapack(name)?;
        let link = pack.path.symlink_metadata().is_ok_and(|m| m.is_symlink());
        let removed = if pack.folder && !link {
            std::fs::remove_dir_all(&pack.path)
        } else {
            // Windows removes a link to a folder with `remove_dir`
            std::fs::remove_file(&pack.path).or_else(|e| {
                if link {
                    std::fs::remove_dir(&pack.path)
                } else {
                    Err(e)
                }
            })
        };
        removed.map_err(ServerError::io(&pack.path))
    }
}
