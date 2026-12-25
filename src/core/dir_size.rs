//! How much the directories of rml take on the disk.

use std::path::{Path, PathBuf};

use musutils::fs::config::ConfigError;

use super::cancellation::CancellationToken;
use super::config::{Paths, get_instances_path, get_servers_path};

/// A directory that rml keeps data in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DataDir {
    Versions,
    Assets,
    Libraries,
    Runtimes,
    Instances,
    Servers,
}

/// What is in a directory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct DirSize {
    /// The lengths of the files, not the space the disk gives them.
    pub bytes: u64,
    pub files: u64,
    /// Entries that could not be read; they are not in the other numbers.
    pub unreadable: u64,
}

/// Every [`DataDir`] with where it is, as `paths.json` and the overrides say.
pub fn data_dirs() -> Result<Vec<(DataDir, PathBuf)>, ConfigError> {
    let paths = Paths::load()?;
    let expand = |path: String| musutils::fs::expand(path);
    Ok(vec![
        (DataDir::Versions, paths.versions_pathbuf()),
        (DataDir::Assets, paths.assets_pathbuf()),
        (DataDir::Libraries, paths.libs_pathbuf()),
        (DataDir::Runtimes, paths.runtime_pathbuf()),
        (DataDir::Instances, expand(get_instances_path()?)),
        (DataDir::Servers, expand(get_servers_path()?)),
    ])
}

/// Adds up the files under `dir`, which may be a link itself; links inside it are
/// neither followed nor counted. A missing directory is empty. Blocks, for as long
/// as there are files to look at; `None` once `cancel` is cancelled.
pub fn dir_size(dir: &Path, cancel: &CancellationToken) -> Option<DirSize> {
    let mut size = DirSize::default();
    let mut left = vec![dir.to_path_buf()];
    while let Some(dir) = left.pop() {
        if cancel.is_cancelled() {
            return None;
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            // Also one that was removed meanwhile
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                size.unreadable += 1;
                continue;
            }
        };
        for entry in entries {
            if cancel.is_cancelled() {
                return None;
            }
            // `file_type` and `metadata` of an entry do not follow links
            let found = entry.and_then(|entry| {
                let kind = entry.file_type()?;
                let length = match kind.is_file() {
                    true => Some(entry.metadata()?.len()),
                    false => None,
                };
                Ok((kind.is_dir(), length, entry.path()))
            });
            match found {
                Ok((true, _, path)) => left.push(path),
                Ok((false, Some(length), _)) => {
                    size.files += 1;
                    size.bytes = size.bytes.saturating_add(length);
                }
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => size.unreadable += 1,
            }
        }
    }
    Some(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dir_size_counts_files_and_no_links() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("data");
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("one"), [0; 10]).unwrap();
        std::fs::write(dir.join("a/b/two"), [0; 5]).unwrap();
        let outside = root.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("big"), [0; 100]).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(&outside, dir.join("linked-dir")).unwrap();
            symlink(outside.join("big"), dir.join("linked-file")).unwrap();
        }

        let cancel = CancellationToken::new();
        let size = dir_size(&dir, &cancel).unwrap();
        assert_eq!((size.bytes, size.files, size.unreadable), (15, 2, 0));
        assert_eq!(
            dir_size(&root.path().join("missing"), &cancel),
            Some(DirSize::default())
        );
        // A file is no directory
        assert_eq!(dir_size(&dir.join("one"), &cancel).unwrap().unreadable, 1);
        cancel.cancel();
        assert_eq!(dir_size(&dir, &cancel), None);
    }

    #[cfg(unix)]
    #[test]
    fn dir_size_goes_on_past_what_cannot_be_read() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let closed = root.path().join("closed");
        std::fs::create_dir(&closed).unwrap();
        std::fs::write(root.path().join("open"), [0; 3]).unwrap();
        let set = |mode| {
            std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(mode)).unwrap()
        };
        set(0o000);
        // Root reads it all the same
        let closed_to_us = std::fs::read_dir(&closed).is_err();
        let size = dir_size(root.path(), &CancellationToken::new()).unwrap();
        set(0o700);
        assert_eq!((size.bytes, size.files), (3, 1));
        assert_eq!(size.unreadable, u64::from(closed_to_us));
    }
}
