//! The lock file of `mods`, kept up to date by an upgrade.

use std::path::Path;

use super::apply::Staged;
use super::dto::UpgradeKind;
use super::error::UpgradeError;
use crate::extra::resman::mods::{ModLock, ModLockEntry, load_lock, parse::analyze_jar, save_lock};

const LOCK_FILE: &str = "rml-mods.lock.json";

/// Packs have no lock file.
pub(super) fn read(dir: &Path, kind: UpgradeKind) -> Result<Option<ModLock>, UpgradeError> {
    let path = dir.join(LOCK_FILE);
    if kind != UpgradeKind::Mods || !path.is_file() {
        return Ok(None);
    }
    Ok(Some(load_lock(&path)?))
}

pub(super) fn update(mut lock: ModLock, dir: &Path, files: &[Staged]) -> Result<(), UpgradeError> {
    for file in files {
        if let Some(old) = &file.old {
            // A file that was not locked stays unlisted
            let before = lock.entries.len();
            lock.entries.retain(|entry| entry.filename != *old);
            if lock.entries.len() == before {
                continue;
            }
        }
        let info = analyze_jar(&dir.join(&file.name)).ok();
        lock.entries.retain(|entry| entry.filename != file.name);
        lock.entries.push(ModLockEntry {
            filename: file.name.clone(),
            sha1: file.sha1.clone(),
            enabled: !file.name.ends_with(".disabled"),
            id: info.as_ref().and_then(|i| i.id.clone()),
            version: info.as_ref().and_then(|i| i.version.clone()),
        });
    }
    lock.entries.sort_by(|a, b| a.filename.cmp(&b.filename));
    save_lock(&dir.join(LOCK_FILE), &lock)?;
    Ok(())
}
