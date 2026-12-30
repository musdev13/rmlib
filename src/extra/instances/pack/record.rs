//! `rml-pack.json`: what the modpack put into its instance.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::error::PackError;
#[cfg(feature = "curseforge")]
use crate::extra::instances::curseforge::{is_curseforge_pack, open};
use crate::extra::instances::snapshot::{PACK_FILE, is_pack_path};
use crate::extra::instances::{Loader, Skipped};
use crate::extra::modrinth::hash::sha1_file;
use crate::extra::modrinth::{MrpackFile, Pack, PackSide, with_slashes};

const SCHEMA: u32 = 1;
/// With files of CurseForge, which an older rml could not get.
const CURSEFORGE_SCHEMA: u32 = 2;
const MODRINTH_FILES: &str = "https://cdn.modrinth.com/data/";

/// The numbers of a file on CurseForge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct FileId {
    pub project: u32,
    pub file: u32,
}

/// Where a file of CurseForge can be had. It is asked for each time: neither addresses
/// nor names of CurseForge are stored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(not(feature = "curseforge"), allow(dead_code))]
pub(in crate::extra::instances) enum Place {
    #[default]
    NotAsked,
    Address,
    Here(PathBuf),
    BrowserOnly,
    Gone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::extra::instances) struct PackFile {
    #[serde(flatten)]
    pub file: MrpackFile,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curseforge: Option<FileId>,
    /// The ids of the mods in a file of CurseForge. Versions from other sites have them too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mods: Vec<String>,
    #[serde(skip)]
    pub place: Place,
}

impl From<MrpackFile> for PackFile {
    fn from(file: MrpackFile) -> Self {
        Self {
            file,
            curseforge: None,
            mods: Vec::new(),
            place: Place::NotAsked,
        }
    }
}

impl PackFile {
    pub(super) fn item(&self) -> Item<'_> {
        Item {
            path: &self.file.path,
            sha1: &self.file.sha1,
            file: Some(self),
        }
    }

    /// The key of its project: an id of Modrinth, or a number of CurseForge with `cf:`.
    pub fn project(&self) -> Option<String> {
        if let Some(id) = &self.curseforge {
            return Some(curseforge_project(id.project));
        }
        self.file.downloads.iter().find_map(|url| {
            let (project, _) = url.strip_prefix(MODRINTH_FILES)?.split_once('/')?;
            Some(project.to_string())
        })
    }
}

/// The ids of the mods in a file, as far as this build can read them.
#[cfg_attr(not(feature = "resman-mods"), allow(unused_variables))]
pub(super) fn mod_ids(path: &Path, loader: Option<Loader>) -> Vec<String> {
    #[cfg(feature = "resman-mods")]
    if let Some(loader) = loader {
        return crate::extra::resman::mods::compat::mod_ids(path, loader);
    }
    Vec::new()
}

pub(super) fn curseforge_project(id: u32) -> String {
    format!("cf:{id}")
}

pub(super) fn is_curseforge(project: &str) -> bool {
    project.starts_with("cf:")
}

/// A file that the instance still waits for: only a browser may download it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::extra::instances) struct Awaited {
    #[serde(flatten)]
    pub id: FileId,
    pub required: bool,
    /// An older file of the project, which the instance has until this one comes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instead: Option<u32>,
}

#[cfg_attr(not(feature = "curseforge"), allow(dead_code))]
impl Awaited {
    pub fn of(file: &PackFile) -> Option<Self> {
        Some(Self {
            id: file.curseforge?,
            required: !file.file.optional,
            instead: None,
        })
    }

    pub fn gone(&self) -> Skipped {
        Skipped::Gone {
            project: self.id.project,
            file: self.id.file,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Record {
    schema: u32,
    /// Of the `.mrpack` or `.zip` file.
    pub sha1: String,
    /// Of the `.zip` file, by which CurseForge knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<u32>,
    pub dependencies: BTreeMap<String, String>,
    pub files: Vec<PackFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub awaited: Vec<Awaited>,
    #[serde(default)]
    pub skipped: BTreeSet<String>,
    /// Files inside the archive, with their SHA-1.
    pub overrides: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Item<'a> {
    pub path: &'a str,
    pub sha1: &'a str,
    /// `None` if it is inside the archive.
    pub file: Option<&'a PackFile>,
}

impl<'a> Item<'a> {
    pub fn project(&self) -> Option<String> {
        self.file.and_then(PackFile::project)
    }

    pub fn directory(&self) -> &'a str {
        self.path.rsplit_once('/').map_or("", |(dir, _)| dir)
    }
}

/// Without worlds and what else a pack may not change.
pub(super) struct Archive {
    pub pack: Pack,
    /// Index and size, by path.
    pub entries: BTreeMap<String, (usize, u64)>,
    /// For a `.zip` of CurseForge.
    pub curseforge: Option<Numbered>,
}

#[cfg_attr(not(feature = "curseforge"), allow(dead_code))]
pub(super) struct Numbered {
    pub files: Vec<Awaited>,
    fingerprint: u32,
}

impl Archive {
    pub fn open(path: &Path) -> Result<Self, PackError> {
        #[cfg(feature = "curseforge")]
        if is_curseforge_pack(path) {
            let (pack, files) = open(path)?;
            let fingerprint =
                crate::extra::curseforge::fingerprint_file(path).map_err(PackError::io(path))?;
            let numbered = Numbered { files, fingerprint };
            return Ok(Self::of(pack, Some(numbered)));
        }
        Ok(Self::of(Pack::open(path, PackSide::Client, &[])?, None))
    }

    fn of(mut pack: Pack, curseforge: Option<Numbered>) -> Self {
        pack.files.retain(|file| is_pack_path(&file.path));
        let entries = std::mem::take(&mut pack.overrides)
            .into_iter()
            .filter(|entry| !entry.dir)
            .map(|entry| (with_slashes(&entry.path), (entry.index, entry.size)))
            .filter(|(name, _)| is_pack_path(name))
            .collect();
        Self {
            pack,
            entries,
            curseforge,
        }
    }

    pub fn record(&mut self, path: &Path) -> Result<Record, PackError> {
        let mut overrides = BTreeMap::new();
        for (name, (index, _)) in &self.entries {
            overrides.insert(name.clone(), self.pack.sha1(*index)?);
        }
        let fingerprint = self.curseforge.as_ref().map(|c| c.fingerprint);
        Ok(Record {
            schema: match fingerprint {
                Some(_) => CURSEFORGE_SCHEMA,
                None => SCHEMA,
            },
            sha1: sha1_file(path)?,
            fingerprint,
            dependencies: self.pack.info.dependencies.clone(),
            files: self.pack.files.iter().cloned().map(Into::into).collect(),
            awaited: Vec::new(),
            skipped: BTreeSet::new(),
            overrides,
        })
    }
}

impl Record {
    pub fn read(instance: &str, dir: &Path) -> Result<(Self, Vec<u8>), PackError> {
        let path = dir.join(PACK_FILE);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(PackError::NoRecord(instance.to_string()));
            }
            Err(e) => return Err(PackError::io(&path)(e)),
        };
        let invalid = |reason: String| PackError::Record {
            path: path.clone(),
            reason,
        };
        let record: Record = serde_json::from_slice(&bytes).map_err(|e| invalid(e.to_string()))?;
        if ![SCHEMA, CURSEFORGE_SCHEMA].contains(&record.schema) {
            return Err(invalid("made by a newer rml".into()));
        }
        if let Some(bad) = record.paths().find(|path| !is_pack_path(path)) {
            return Err(invalid(format!("unsafe path {bad:?}")));
        }
        Ok((record, bytes))
    }

    pub fn write(&self, dir: &Path) -> Result<(), PackError> {
        let path = dir.join(PACK_FILE);
        let text = serde_json::to_vec_pretty(self)
            .map_err(|e| PackError::io(&path)(std::io::Error::other(e)))?;
        musutils::fs::write_atomic(&path, text).map_err(PackError::io(&path))
    }

    pub fn note_mods(&mut self, dir: &Path, loader: Option<Loader>) {
        let unknown = |file: &&mut PackFile| file.curseforge.is_some() && file.mods.is_empty();
        for file in self.files.iter_mut().filter(unknown) {
            let path = dir.join(&file.file.path);
            let ids = mod_ids(&path, loader);
            // A file of the player can have its name
            let is_it = |sha1: String| sha1.eq_ignore_ascii_case(&file.file.sha1);
            if !ids.is_empty() && sha1_file(&path).is_ok_and(is_it) {
                file.mods = ids;
            }
        }
    }

    /// Without what CurseForge answered, which may not be stored.
    pub fn forget_places(&mut self) {
        for file in self.files.iter_mut().filter(|f| f.curseforge.is_some()) {
            file.file.downloads.clear();
            file.place = Place::NotAsked;
        }
    }

    pub fn paths(&self) -> impl Iterator<Item = &String> {
        let files = self.files.iter().map(|file| &file.file.path);
        files.chain(self.overrides.keys())
    }

    /// Without those left out. One inside the archive replaces a downloaded one.
    pub fn items(&self) -> BTreeMap<&str, Item<'_>> {
        let downloads = self
            .files
            .iter()
            .filter(|file| !self.skipped.contains(&file.file.path))
            .map(PackFile::item);
        let stored = self.overrides.iter().map(|(path, sha1)| Item {
            path,
            sha1,
            file: None,
        });
        downloads.chain(stored).map(|i| (i.path, i)).collect()
    }
}
