use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek};
use std::path::{Path, PathBuf};

use super::metadata::{self, Declared, Relation};
use super::{fabric, maven};
use crate::extra::instances::Loader;
use crate::extra::resman::archive::read_entry_up_to;

const MAX_DEPTH: usize = 4;
const MAX_PACKED: u64 = 64 * 1024 * 1024;

pub(crate) struct ModFile {
    pub path: PathBuf,
    /// The name it has in `mods` or gets there.
    pub name: String,
    /// Only pairs with a changed file are reported: the others were there before.
    pub changed: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Conflict {
    pub file: String,
    pub id: String,
    /// The file with `id`; `None` if it is the game or the loader.
    pub other: Option<String>,
    pub version: String,
    pub wanted: String,
    /// `wanted` are the versions `file` does not work with.
    pub breaks: bool,
}

pub(super) enum Wanted {
    Range(String),
    Any(Vec<Wanted>),
    All(Vec<Wanted>),
}

impl Wanted {
    /// `None` if it cannot be told.
    fn fits(&self, version: &str, rules: Loader) -> Option<bool> {
        let each = |list: &[Wanted]| -> Option<Vec<bool>> {
            list.iter().map(|w| w.fits(version, rules)).collect()
        };
        match self {
            Wanted::Range(range) => match rules {
                Loader::Fabric => fabric::fits(range, version),
                Loader::Quilt => fabric::fits_quilt(range, version),
                Loader::NeoForge | Loader::Forge => maven::fits(range, version),
            },
            Wanted::Any(any) => Some(each(any)?.contains(&true)),
            Wanted::All(all) => Some(!each(all)?.contains(&false)),
        }
    }
}

impl fmt::Display for Wanted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (list, separator) = match self {
            Wanted::Range(range) => return f.write_str(range),
            Wanted::Any(list) => (list, " or "),
            Wanted::All(list) => (list, " and "),
        };
        for (at, wanted) in list.iter().enumerate() {
            if at > 0 {
                f.write_str(separator)?;
            }
            write!(f, "{wanted}")?;
        }
        Ok(())
    }
}

impl Relation {
    /// True if it cannot be told.
    fn accepts(&self, version: Option<&str>, loader: Loader) -> bool {
        // Quilt has an order of its own for other versions of Fabric mods
        let version = version.filter(|version| {
            loader != Loader::Quilt || self.rules != Loader::Fabric || fabric::is_semantic(version)
        });
        version
            .and_then(|version| self.wanted.fits(version, self.rules))
            .is_none_or(|fits| fits != self.breaks)
    }
}

pub(super) fn open(path: &Path) -> Option<zip::ZipArchive<BufReader<File>>> {
    zip::ZipArchive::new(BufReader::new(File::open(path).ok()?)).ok()
}

/// `platform` are the versions of what is no file, the game and the loader.
pub(crate) fn conflicts(
    files: &[ModFile],
    loader: Loader,
    platform: &[(&str, &str)],
) -> Vec<Conflict> {
    struct Present<'a> {
        version: Option<&'a str>,
        file: Option<&'a ModFile>,
    }
    let read: Vec<(&ModFile, Declared)> = files
        .iter()
        .filter_map(|file| Some((file, metadata::read(&mut open(&file.path)?, loader)?)))
        .collect();
    let mut present: HashMap<&str, Vec<Present<'_>>> = HashMap::new();
    for (id, version) in platform {
        present.entry(id).or_default().push(Present {
            version: Some(version),
            file: None,
        });
    }
    for (file, declared) in &read {
        for (id, version) in &declared.mods {
            present.entry(id).or_default().push(Present {
                version: version.as_deref(),
                file: Some(file),
            });
        }
    }

    // Read only if needed: there can be hundreds of them
    let mut packed: Option<HashMap<String, Vec<Option<String>>>> = None;
    let mut found = Vec::new();
    for (file, declared) in &read {
        for relation in &declared.relations {
            let Some(others) = present.get(relation.id.as_str()) else {
                continue;
            };
            let changed = |other: &Present<'_>| other.file.is_some_and(|f| f.changed);
            let own = |other: &Present<'_>| other.file.is_some_and(|f| std::ptr::eq(f, *file));
            if !(file.changed || others.iter().any(changed)) || others.iter().any(own) {
                continue;
            }
            // Fabric and Quilt choose a version that fits, NeoForge and Forge the newest one
            let newest_counts = matches!(loader, Loader::NeoForge | Loader::Forge)
                && others.iter().all(|other| other.file.is_some());
            let accepted = |version| relation.accepts(version, loader);
            if !newest_counts && others.iter().any(|other| accepted(other.version)) {
                continue;
            }
            let packed = packed.get_or_insert_with(|| packed_mods(&read, loader));
            let inside = packed.get(&relation.id).into_iter().flatten();
            let mut versions = others
                .iter()
                .map(|other| other.version)
                .chain(inside.map(Option::as_deref));
            let (other, version) = if newest_counts {
                let known: Option<Vec<&str>> = versions.collect();
                let newest = known.and_then(|v| v.into_iter().max_by(|a, b| maven::order(a, b)));
                if accepted(newest) {
                    continue;
                }
                (others.iter().find(|other| other.version == newest), newest)
            } else if versions.any(accepted) {
                continue;
            } else {
                let other = others.iter().find(|o| changed(o)).or(others.first());
                (other, other.and_then(|other| other.version))
            };
            let conflict = Conflict {
                file: file.name.clone(),
                id: relation.id.clone(),
                other: other.and_then(|o| o.file).map(|other| other.name.clone()),
                version: version.unwrap_or_default().to_string(),
                wanted: relation.wanted.to_string(),
                breaks: relation.breaks,
            };
            // Two mods of one file can need the same
            if !found.contains(&conflict) {
                found.push(conflict);
            }
        }
    }
    found
}

fn packed_mods(
    read: &[(&ModFile, Declared)],
    loader: Loader,
) -> HashMap<String, Vec<Option<String>>> {
    fn collect<R: Read + Seek>(
        zip: &mut zip::ZipArchive<R>,
        nested: &[String],
        loader: Loader,
        depth: usize,
        found: &mut HashMap<String, Vec<Option<String>>>,
    ) {
        for path in nested {
            let Some(mut zip) = read_entry_up_to(zip, path, MAX_PACKED)
                .and_then(|bytes| zip::ZipArchive::new(Cursor::new(bytes)).ok())
            else {
                continue;
            };
            let Some(declared) = metadata::read(&mut zip, loader) else {
                continue;
            };
            for (id, version) in declared.mods {
                found.entry(id).or_default().push(version);
            }
            if depth < MAX_DEPTH {
                collect(&mut zip, &declared.nested, loader, depth + 1, found);
            }
        }
    }
    let mut found = HashMap::new();
    for (file, declared) in read {
        if !declared.nested.is_empty()
            && let Some(mut zip) = open(&file.path)
        {
            collect(&mut zip, &declared.nested, loader, 1, &mut found);
        }
    }
    found
}
