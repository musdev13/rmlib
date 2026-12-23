//! Walking and removing without following links.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{CleanCategory, CleanDirs, CleanItem};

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

pub(super) fn size(path: &Path) -> u64 {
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

/// A name the launcher gives to a file it has not finished.
fn is_temporary(name: &str) -> bool {
    name.starts_with(".rmlib.part-")
        || (name.starts_with('.')
            && [".part-", ".tmp-"].iter().any(|marker| {
                name.rsplit_once(marker)
                    .is_some_and(|(_, rest)| numbers(rest))
            }))
}

fn is_old(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|time| time.elapsed().ok())
        .is_some_and(|age| age > TEMPORARY_AGE)
}

/// Old unfinished files anywhere below `dir`.
pub(super) fn temporary(dir: &Path, found: &mut impl FnMut(PathBuf)) {
    walk(dir, &mut |path| {
        if is_temporary(name(&path)) && is_old(&path) {
            found(path);
        }
    });
}

/// Directories of the NeoForge installer, left when it was killed.
pub(super) fn installer_leftovers(versions: &Path) -> Vec<PathBuf> {
    entries(&versions.join("modloaders/neoforge"))
        .into_iter()
        .filter(|(path, kind)| kind.is_dir() && name(path).starts_with(".tmp") && is_old(path))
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

#[cfg(test)]
mod tests {
    use super::is_temporary;

    #[test]
    fn only_the_launchers_temporary_names_match() {
        for name in [".rmlib.part-abc", ".x.jar.part-12-0", ".rml.json.tmp-9-3"] {
            assert!(is_temporary(name), "{name}");
        }
        for name in [
            ".x.part-a-1",
            "x.part-1-2",
            ".x.tmp-1",
            ".minecraft",
            "a.tmp",
        ] {
            assert!(!is_temporary(name), "{name}");
        }
    }
}
