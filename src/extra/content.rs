//! What installing from Modrinth and CurseForge has in common.

use std::path::{Path, PathBuf};

use tempfile::TempPath;

use crate::core::version::install::sha1_file;

/// A file of an install and, unless it is there already, its download. No file gets its
/// name before all of them are here.
pub(super) type Fetched<T> = (T, Option<TempPath>);

/// Puts the downloaded files of an install at their places. Unless it is
/// [kept](Self::keep), the new ones are removed again.
pub(super) struct Placing {
    overwrite: bool,
    new: Vec<PathBuf>,
}

impl Placing {
    pub fn new(overwrite: bool) -> Self {
        Self {
            overwrite,
            new: Vec::new(),
        }
    }

    /// Returns where the file is: another one with the name of `path` stays there,
    /// unless it is overwritten.
    pub fn place(
        &mut self,
        temp: TempPath,
        path: &Path,
        sha1: Option<&str>,
    ) -> std::io::Result<PathBuf> {
        let mut path = path.to_path_buf();
        let is_taken = path.exists();
        if is_taken && sha1.is_some_and(|sha1| has_sha1(&path, sha1)) {
            return Ok(path);
        }
        if self.overwrite {
            temp.persist(&path).map_err(|e| e.error)?;
        } else {
            if is_taken {
                path = free_name(&path).ok_or_else(|| {
                    std::io::Error::other(format!(
                        "could not resolve filename conflict for {}",
                        path.display()
                    ))
                })?;
            }
            temp.persist_noclobber(&path).map_err(|e| e.error)?;
        }
        if !(is_taken && self.overwrite) {
            self.new.push(path.clone());
        }
        Ok(path)
    }

    pub fn keep(mut self) {
        self.new.clear();
    }
}

impl Drop for Placing {
    fn drop(&mut self) {
        for path in &self.new {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub(super) fn has_sha1(path: &Path, sha1: &str) -> bool {
    sha1_file(path).is_ok_and(|actual| actual.eq_ignore_ascii_case(sha1))
}

/// The first of `name (1).jar`, `name (2).jar` and so on that is not there.
fn free_name(path: &Path) -> Option<PathBuf> {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let ext = path
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    (1..1000)
        .map(|i| {
            if ext.is_empty() {
                path.with_file_name(format!("{stem} ({i})"))
            } else {
                path.with_file_name(format!("{stem} ({i}).{ext}"))
            }
        })
        .find(|candidate| !candidate.exists())
}

/// The version number or file name without the names of the loaders.
pub(super) fn release(name: &str) -> Vec<String> {
    name.to_lowercase()
        .replace("quilt", " ")
        .replace("fabric", " ")
        // Loaders of plugins
        .replace("paper", " ")
        .replace("spigot", " ")
        .replace("bukkit", " ")
        .replace("purpur", " ")
        .replace("folia", " ")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_install_that_fails_leaves_nothing_new() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        let file = |text: &str| {
            let temp = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
            std::fs::write(temp.path(), text).unwrap();
            temp.into_temp_path()
        };
        std::fs::write(path("old.jar"), "old").unwrap();
        std::fs::create_dir(path("folder.jar")).unwrap();
        let names = || {
            let entries = std::fs::read_dir(dir.path()).unwrap();
            let mut names: Vec<_> = entries.map(|e| e.unwrap().file_name()).collect();
            names.sort();
            names
        };
        let before = names();

        let mut placing = Placing::new(true);
        placing.place(file("new"), &path("new.jar"), None).unwrap();
        let failed = placing.place(file("x"), &path("folder.jar"), None);
        assert!(failed.is_err());
        drop(placing);
        assert_eq!(names(), before);

        let sha1 = sha1_file(&path("old.jar")).unwrap();
        let mut placing = Placing::new(false);
        let same = placing.place(file("old"), &path("old.jar"), Some(&sha1));
        assert_eq!(same.unwrap(), path("old.jar"));
        let other = placing.place(file("other"), &path("old.jar"), None);
        assert_eq!(other.unwrap(), path("old (1).jar"));
        placing.keep();
        assert_eq!(std::fs::read(path("old.jar")).unwrap(), b"old");
        assert_eq!(std::fs::read(path("old (1).jar")).unwrap(), b"other");
    }
}
