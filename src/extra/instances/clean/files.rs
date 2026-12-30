//! Walking and removing without following links.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{CleanCategory, CleanDirs, CleanItem, proof};

// A download or a write that was started a moment ago may still be running
const TEMPORARY_AGE: Duration = Duration::from_secs(3600);

/// The entries of a directory; none if it cannot be listed.
pub(super) fn entries(dir: &Path) -> Vec<(PathBuf, std::fs::FileType)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<_> = entries
        .flatten()
        .filter_map(|entry| Some((entry.path(), entry.file_type().ok()?)))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub(super) fn name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

/// Every ordinary file below `dir`.
pub(super) fn walk(dir: &Path, found: &mut impl FnMut(PathBuf)) {
    for (path, kind) in entries(dir) {
        if kind.is_dir() {
            walk(&path, found);
        } else if kind.is_file() {
            found(path);
        }
    }
}

pub(crate) fn size(path: &Path) -> u64 {
    match path.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() => entries(path).iter().map(|(p, _)| size(p)).sum(),
        Ok(metadata) if metadata.is_file() => metadata.len(),
        _ => 0,
    }
}

fn numbers(text: &str) -> bool {
    text.split_once('-').is_some_and(|(a, b)| {
        [a, b]
            .iter()
            .all(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
    })
}

/// A name the launcher gives to a file it has not finished, with the name the file
/// was to get, if the temporary name tells it.
pub(super) fn temporary_target(name: &str) -> Option<Option<&str>> {
    if name.starts_with(".rmlib.part-") {
        return Some(None);
    }
    let name = name.strip_prefix('.')?;
    [".part-", ".tmp-"].iter().find_map(|marker| {
        name.rsplit_once(marker)
            .filter(|(target, rest)| !target.is_empty() && numbers(rest))
            .map(|(target, _)| Some(target))
    })
}

fn is_old(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|time| time.elapsed().ok())
        .is_some_and(|age| age > TEMPORARY_AGE)
}

/// Which shared directory is looked through.
#[derive(Clone, Copy)]
pub(super) enum Area {
    Versions,
    Libraries,
    Assets,
    Runtime,
}

/// Old unfinished files below `dir`, in the places where the launcher writes.
pub(super) fn temporary(dir: &Path, area: Area, found: &mut impl FnMut(PathBuf)) {
    walk(dir, &mut |path| {
        let Some(target) = temporary_target(name(&path)) else {
            return;
        };
        let ours = path.strip_prefix(dir).ok().is_some_and(|relative| {
            let parts: Vec<_> = relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect();
            proof::written_here(area, &parts, target)
        });
        if ours && is_old(&path) {
            found(path);
        }
    });
}

/// Directories of the NeoForge and Forge installers, left when they were killed.
pub(super) fn installer_leftovers(versions: &Path) -> Vec<PathBuf> {
    ["neoforge", "forge"]
        .into_iter()
        .flat_map(|loader| entries(&versions.join("modloaders").join(loader)))
        .filter(|(path, kind)| kind.is_dir() && proof::installer(path) && is_old(path))
        .map(|(path, _)| path)
        .collect()
}

/// Removes the directories above `path` that became empty, up to `root`.
fn prune(path: &Path, root: &Path) {
    let mut dir = path.parent();
    while let Some(parent) = dir {
        if parent == root || !parent.starts_with(root) || std::fs::remove_dir(parent).is_err() {
            break;
        }
        dir = parent.parent();
    }
}

pub(super) fn remove(item: &CleanItem, dirs: &CleanDirs) -> io::Result<()> {
    let path = &item.path;
    let metadata = path.symlink_metadata()?;
    match item.category {
        CleanCategory::Versions => {
            let id = name(path);
            // Without its JSON a version is not installed: it goes first
            for file in [format!("{id}.json"), format!("{id}.jar")] {
                match std::fs::remove_file(path.join(file)) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
            }
            // Anything else in the directory is not ours
            let _ = std::fs::remove_dir(path);
        }
        CleanCategory::Natives => remove_natives(path)?,
        CleanCategory::Java if metadata.is_dir() => {
            match std::fs::remove_file(path.join(crate::core::java::runtime_version_file())) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            std::fs::remove_dir_all(path)?;
        }
        _ if metadata.is_dir() => std::fs::remove_dir_all(path)?,
        _ => std::fs::remove_file(path)?,
    }
    let root = match item.category {
        CleanCategory::Libraries => Some(&dirs.libs),
        CleanCategory::Assets => Some(&dirs.assets),
        CleanCategory::LoaderProfiles => Some(&dirs.versions),
        _ => None,
    };
    if let Some(root) = root {
        // The plan lists paths below the resolved root
        prune(path, &root.canonicalize().unwrap_or_else(|_| root.clone()));
    }
    Ok(())
}

/// Only native libraries go, and the directories that this empties.
fn remove_natives(dir: &Path) -> io::Result<()> {
    for (path, kind) in entries(dir) {
        if kind.is_dir() {
            remove_natives(&path)?;
        } else if kind.is_file() && proof::native_file(name(&path)) {
            std::fs::remove_file(&path)?;
        }
    }
    std::fs::remove_dir(dir)
}

#[cfg(test)]
mod tests {
    use super::temporary_target;

    #[test]
    fn only_the_launchers_temporary_names_match() {
        for name in [".rmlib.part-abc", ".x.jar.part-12-0", ".rml.json.tmp-9-3"] {
            assert!(temporary_target(name).is_some(), "{name}");
        }
        for name in [
            ".x.part-a-1",
            "x.part-1-2",
            ".x.tmp-1",
            ".minecraft",
            "a.tmp",
        ] {
            assert!(temporary_target(name).is_none(), "{name}");
        }
    }
}
