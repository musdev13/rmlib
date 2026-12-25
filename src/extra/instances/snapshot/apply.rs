//! Making the covered files of an instance match a stored state.

use std::path::{Path, PathBuf};

use super::dto::{Change, Manifest, Node, SnapshotEvent, State};
use super::error::SnapshotError;
use super::objects::{Objects, hash_file};
use super::scan::{Found, pack_files, scan, was_covered};
use crate::core::version::install::sha1_file;
use crate::extra::profiles::DEFAULT_INSTANCE_FILE;

/// Also what a later pack brought and nobody changed: a return to `manifest` removes it.
pub(super) fn current_state(dir: &Path, manifest: &Manifest) -> Result<State, SnapshotError> {
    let pack = match manifest.coverage {
        0 => Default::default(),
        _ => pack_files(dir),
    };
    let of_pack = |path: &str, found: &Found| match found {
        Found::File(file) => pack
            .get(path)
            .is_some_and(|sha1| sha1_file(file).is_ok_and(|now| now.eq_ignore_ascii_case(sha1))),
        Found::Link { .. } => false,
    };
    scan(dir, &manifest.paths())?
        .into_iter()
        .filter(|(path, found)| {
            manifest.files.contains_key(path)
                || was_covered(path, manifest.coverage)
                || of_pack(path, found)
        })
        .map(|(path, found)| {
            let node = match found {
                Found::File(file) => {
                    let (sha256, size) = hash_file(&file).map_err(SnapshotError::io(&file))?;
                    Node::File { sha256, size }
                }
                Found::Link { link, dir } => Node::Link { link, dir },
            };
            Ok((path, node))
        })
        .collect()
}

pub(super) fn changes(current: &State, target: &State) -> Vec<Change> {
    let mut out: Vec<Change> = current
        .keys()
        // The settings file is what makes the directory an instance
        .filter(|path| !target.contains_key(*path) && *path != DEFAULT_INSTANCE_FILE)
        .map(|path| Change::Remove(path.clone()))
        .collect();
    for (path, node) in target {
        match current.get(path) {
            None => out.push(Change::Add(path.clone())),
            Some(old) if old != node => out.push(Change::Replace(path.clone())),
            Some(_) => {}
        }
    }
    out
}

/// The real path of `relative`, refused if it would lead through a link.
pub(crate) fn locate(dir: &Path, relative: &str, create: bool) -> Result<PathBuf, SnapshotError> {
    let mut path = dir.to_path_buf();
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        if parts.peek().is_none() {
            break;
        }
        match path.symlink_metadata() {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(SnapshotError::invalid(
                    &path,
                    "not a directory; refusing to write through it",
                ));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && create => {
                std::fs::create_dir(&path).map_err(SnapshotError::io(&path))?;
            }
            Err(e) => return Err(SnapshotError::io(&path)(e)),
        }
    }
    Ok(path)
}

/// Removes a link itself, never what it points to.
fn remove_entry(path: &Path) -> std::io::Result<()> {
    std::fs::remove_file(path).or_else(|e| {
        // A link to a directory is removed with `remove_dir` on Windows
        if path.is_symlink() {
            std::fs::remove_dir(path)
        } else {
            Err(e)
        }
    })
}

/// Removes a tree of empty directories, failing if it holds anything else.
fn remove_empty(path: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            remove_empty(&entry.path())?;
        }
    }
    std::fs::remove_dir(path)
}

#[cfg(unix)]
fn make_link(link: &str, _dir: bool, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(link, at)
}

#[cfg(windows)]
fn make_link(link: &str, dir: bool, at: &Path) -> std::io::Result<()> {
    if dir {
        std::os::windows::fs::symlink_dir(link, at)
    } else {
        std::os::windows::fs::symlink_file(link, at)
    }
}

/// The caller has verified every object of `manifest`.
pub(super) fn apply(
    dir: &Path,
    objects: &Objects,
    manifest: &Manifest,
    on_event: &dyn Fn(SnapshotEvent),
) -> Result<Vec<Change>, SnapshotError> {
    let target = &manifest.files;
    let current = current_state(dir, manifest)?;
    let changes = changes(&current, target);

    // Removals first: a link or file may be where a directory has to be
    for change in &changes {
        let path = match change {
            Change::Remove(path) => path,
            // A link is replaced by removing it, a file by renaming over it
            Change::Replace(path)
                if matches!(current.get(path), Some(Node::Link { .. }))
                    || matches!(target.get(path), Some(Node::Link { .. })) =>
            {
                path
            }
            _ => continue,
        };
        on_event(SnapshotEvent::Restoring(path.clone()));
        let real = locate(dir, path, false)?;
        remove_entry(&real).map_err(SnapshotError::io(&real))?;
        // Directories left empty go too, the top ones stay
        let mut parent = real.parent();
        while let Some(empty) = parent
            && empty.parent() != Some(dir)
            && empty != dir
            && std::fs::remove_dir(empty).is_ok()
        {
            parent = empty.parent();
        }
    }

    for change in &changes {
        let (Change::Add(path) | Change::Replace(path)) = change else {
            continue;
        };
        let Some(node) = target.get(path) else {
            continue;
        };
        on_event(SnapshotEvent::Restoring(path.clone()));
        let real = locate(dir, path, true)?;
        if real.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            remove_empty(&real).map_err(SnapshotError::io(&real))?;
        }
        match node {
            Node::File { sha256, .. } => objects.extract(sha256, &real)?,
            Node::Link { link, dir } => {
                make_link(link, *dir, &real).map_err(SnapshotError::io(&real))?
            }
        }
    }
    Ok(changes)
}
