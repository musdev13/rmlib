//! The lock file of `mods`, kept up to date by an upgrade.

use std::path::Path;

use super::dto::UpgradeKind;
use super::error::UpgradeError;
use crate::extra::resman::mods::{ModLock, ModLockEntry, load_lock, parse::analyze_jar, save_lock};

const LOCK_FILE: &str = "rml-mods.lock.json";

/// Packs have no lock file.
pub(crate) fn read(dir: &Path, kind: UpgradeKind) -> Result<Option<ModLock>, UpgradeError> {
    let path = dir.join(LOCK_FILE);
    if kind != UpgradeKind::Mods || !path.is_file() {
        return Ok(None);
    }
    Ok(Some(load_lock(&path)?))
}

/// `files` are the names of old ones, and the names and SHA-1 of new ones.
pub(crate) fn update<'a>(
    mut lock: ModLock,
    dir: &Path,
    files: impl IntoIterator<Item = (Option<&'a str>, Option<(&'a str, &'a str)>)>,
) -> Result<(), UpgradeError> {
    for (old, new) in files {
        if let Some(old) = old {
            // A file that was not locked stays unlisted
            let before = lock.entries.len();
            lock.entries.retain(|entry| entry.filename != *old);
            if lock.entries.len() == before {
                continue;
            }
        }
        let Some((name, sha1)) = new else {
            continue;
        };
        let info = analyze_jar(&dir.join(name)).ok();
        lock.entries.retain(|entry| entry.filename != name);
        lock.entries.push(ModLockEntry {
            filename: name.to_string(),
            sha1: sha1.to_string(),
            enabled: !name.ends_with(".disabled"),
            id: info.as_ref().and_then(|i| i.id.clone()),
            version: info.as_ref().and_then(|i| i.version.clone()),
        });
    }
    lock.entries.sort_by(|a, b| a.filename.cmp(&b.filename));
    save_lock(&dir.join(LOCK_FILE), &lock)?;
    Ok(())
}
