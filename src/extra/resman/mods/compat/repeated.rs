use std::collections::HashMap;
use std::path::Path;

use super::conflicts::{ModFile, open};
use super::metadata;
use crate::extra::instances::Loader;

/// The ids of the mods in a file and of what they stand in for.
pub(crate) fn mod_ids(path: &Path, loader: Loader) -> Vec<String> {
    let declared = open(path).and_then(|mut zip| metadata::read(&mut zip, loader));
    let mods = declared.map(|declared| declared.mods).unwrap_or_default();
    mods.into_iter().map(|(id, _)| id).collect()
}

/// The changed files whose every mod is in one of the others already, with that one: in an
/// unchanged file or an earlier changed one.
#[cfg_attr(not(feature = "curseforge"), allow(dead_code))]
pub(crate) fn repeated(files: &[ModFile], loader: Loader) -> Vec<(String, String)> {
    let ids = |file: &ModFile| mod_ids(&file.path, loader);
    let mut present = HashMap::new();
    for file in files.iter().filter(|file| !file.changed) {
        present.extend(ids(file).into_iter().map(|id| (id, &file.name)));
    }
    let mut found = Vec::new();
    for file in files.iter().filter(|file| file.changed) {
        let ids = ids(file);
        if let Some(first) = ids.first()
            && ids.iter().all(|id| present.contains_key(id))
        {
            found.push((file.name.clone(), present[first].clone()));
        } else {
            present.extend(ids.into_iter().map(|id| (id, &file.name)));
        }
    }
    found
}
