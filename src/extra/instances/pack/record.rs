//! `rml-pack.json`: what the modpack put into its instance.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::error::PackError;
use crate::extra::instances::snapshot::{PACK_FILE, is_pack_path};
use crate::extra::modrinth::hash::sha1_file;
use crate::extra::modrinth::{MrpackFile, Pack, PackSide, with_slashes};

const SCHEMA: u32 = 1;
const MODRINTH_FILES: &str = "https://cdn.modrinth.com/data/";

pub(super) fn project(file: &MrpackFile) -> Option<&str> {
    file.downloads.iter().find_map(|url| {
        let (project, _) = url.strip_prefix(MODRINTH_FILES)?.split_once('/')?;
        Some(project)
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Record {
    schema: u32,
    /// Of the `.mrpack` file.
    pub sha1: String,
    pub dependencies: BTreeMap<String, String>,
    pub files: Vec<MrpackFile>,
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
    pub file: Option<&'a MrpackFile>,
}

impl<'a> Item<'a> {
    pub fn project(&self) -> Option<&'a str> {
        self.file.and_then(project)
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
}

impl Archive {
    pub fn open(path: &Path) -> Result<Self, PackError> {
        let mut pack = Pack::open(path, PackSide::Client, &[])?;
        pack.files.retain(|file| is_pack_path(&file.path));
        let entries = std::mem::take(&mut pack.overrides)
            .into_iter()
            .filter(|entry| !entry.dir)
            .map(|entry| (with_slashes(&entry.path), (entry.index, entry.size)))
            .filter(|(name, _)| is_pack_path(name))
            .collect();
        Ok(Self { pack, entries })
    }

    pub fn record(&mut self, path: &Path) -> Result<Record, PackError> {
        let mut overrides = BTreeMap::new();
        for (name, (index, _)) in &self.entries {
            overrides.insert(name.clone(), self.pack.sha1(*index)?);
        }
        Ok(Record {
            schema: SCHEMA,
            sha1: sha1_file(path)?,
            dependencies: self.pack.info.dependencies.clone(),
            files: self.pack.files.clone(),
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
        if record.schema != SCHEMA {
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

    pub fn paths(&self) -> impl Iterator<Item = &String> {
        let files = self.files.iter().map(|file| &file.path);
        files.chain(self.overrides.keys())
    }

    /// Without those left out. One inside the archive replaces a downloaded one.
    pub fn items(&self) -> BTreeMap<&str, Item<'_>> {
        let downloads = self
            .files
            .iter()
            .filter(|file| !self.skipped.contains(&file.path))
            .map(|file| Item {
                path: &file.path,
                sha1: &file.sha1,
                file: Some(file),
            });
        let stored = self.overrides.iter().map(|(path, sha1)| Item {
            path,
            sha1,
            file: None,
        });
        downloads.chain(stored).map(|i| (i.path, i)).collect()
    }
}
