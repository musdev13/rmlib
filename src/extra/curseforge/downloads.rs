//! Files that the player downloaded in a browser. The folder is only read.

use std::path::{Path, PathBuf};

use super::blocked::BlockedFile;
use crate::core::version::install::sha1_file;

/// The folder where browsers put downloads.
pub fn downloads_dir() -> PathBuf {
    system_dir().unwrap_or_else(|| musutils::fs::expand("~/Downloads"))
}

#[cfg(windows)]
fn system_dir() -> Option<PathBuf> {
    use windows_sys::Win32::UI::Shell::FOLDERID_Downloads;
    crate::extra::known_folder::known_folder(&FOLDERID_Downloads)
}

#[cfg(not(windows))]
fn system_dir() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let config = config
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| musutils::fs::expand("~/.config"));
    let dirs = std::fs::read_to_string(config.join("user-dirs.dirs")).ok()?;
    user_dir(&dirs, &musutils::fs::expand("~"))
}

#[cfg_attr(windows, allow(dead_code))]
fn user_dir(dirs: &str, home: &Path) -> Option<PathBuf> {
    let value = dirs
        .lines()
        .find_map(|line| line.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?;
    let value = value.trim().trim_matches('"');
    let path = match value.strip_prefix("$HOME") {
        Some(inside) => home.join(inside.trim_start_matches('/')),
        None => PathBuf::from(value),
    };
    // A folder that was turned off is the home directory itself
    (path.has_root() && path != home).then_some(path)
}

/// Looks in the folder `dir`, not deeper, for `wanted` by the size and SHA-1, whatever
/// their names are. The answer is in the order of `wanted`.
pub fn find_downloaded(
    dir: &Path,
    wanted: &[BlockedFile],
) -> std::io::Result<Vec<Option<PathBuf>>> {
    let mut found = vec![None; wanted.len()];
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let mut left = wanted.iter().zip(&found);
        let fits = left.any(|(file, path)| path.is_none() && file.size == metadata.len());
        if !metadata.is_file() || !fits {
            continue;
        }
        // One that cannot be read may be another's or still be written
        let Ok(sha1) = sha1_file(&entry.path()) else {
            continue;
        };
        for (file, path) in wanted.iter().zip(&mut found) {
            if path.is_none() && file.sha1.eq_ignore_ascii_case(&sha1) {
                *path = Some(entry.path());
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_of_the_desktop_is_read() {
        let home = std::env::temp_dir();
        let dir = |text: &str| user_dir(text, &home);
        let named = "# x\nXDG_DESKTOP_DIR=\"$HOME/D\"\nXDG_DOWNLOAD_DIR=\"$HOME/Загрузки\"\n";
        assert_eq!(dir(named), Some(home.join("Загрузки")));
        assert_eq!(
            dir("XDG_DOWNLOAD_DIR=\"/data/in\""),
            Some("/data/in".into())
        );
        assert_eq!(dir("XDG_DOWNLOAD_DIR=\"$HOME/\""), None);
        assert_eq!(dir("XDG_DOWNLOAD_DIR=\"in\""), None);
        assert_eq!(dir(""), None);
        assert!(downloads_dir().is_absolute());
    }
}
