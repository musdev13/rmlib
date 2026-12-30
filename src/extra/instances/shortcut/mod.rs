//! Shortcuts that start an instance: desktop entries on Linux and BSD, `.lnk` files
//! on Windows. Only ones made for the instance are replaced or removed.

// Tests build both
#[cfg(any(not(windows), test))]
#[cfg_attr(windows, allow(dead_code, unused_imports))]
mod desktop;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code, unused_imports))]
mod lnk;

use std::fmt;
use std::path::{Path, PathBuf};

use super::error::InstanceError;
use super::store::Instances;
#[cfg(not(windows))]
use desktop as system;
#[cfg(windows)]
use lnk as system;
use system::{
    desktop_dir, entry, exec_path, file_name, icon_value, menu_dir, owns, read, renamed, with_icon,
};

const SUPPORTED: bool = cfg!(any(
    windows,
    all(
        unix,
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android"
        ))
    )
));

#[derive(Debug)]
#[non_exhaustive]
pub enum ShortcutError {
    Instance(InstanceError),
    /// Shortcuts are made on Linux, BSD and Windows.
    Unsupported,
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// A file with the name of the entry that was not made for this instance.
    Foreign(PathBuf),
    /// The path of the launcher cannot be written in a shortcut.
    Launcher(PathBuf),
    /// No home directory, or no desktop directory.
    NoDirectory(&'static str),
}

impl fmt::Display for ShortcutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShortcutError::Instance(e) => write!(f, "{e}"),
            ShortcutError::Unsupported => f.write_str(
                "shortcuts are not supported on this system (Linux, BSD and Windows only)",
            ),
            ShortcutError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            ShortcutError::Foreign(path) => write!(
                f,
                "{} was not made for this instance: not touched",
                path.display()
            ),
            ShortcutError::Launcher(path) if cfg!(windows) => write!(
                f,
                "a shortcut cannot start {}: the path must be absolute, text, without \\\\?\\ and shorter than 260 characters",
                path.display()
            ),
            ShortcutError::Launcher(path) => write!(
                f,
                "a desktop entry cannot start {}: the path must be absolute, text, and have no '=' or control characters",
                path.display()
            ),
            ShortcutError::NoDirectory(what) => write!(f, "no {what} directory"),
        }
    }
}

impl std::error::Error for ShortcutError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ShortcutError::Instance(e) => Some(e),
            ShortcutError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<InstanceError> for ShortcutError {
    fn from(e: InstanceError) -> Self {
        ShortcutError::Instance(e)
    }
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> ShortcutError {
    let path = path.to_path_buf();
    move |source| ShortcutError::Io { path, source }
}

/// The application menu and the desktop, where there are any.
pub(super) type Folders = [Option<PathBuf>; 2];

pub(super) fn folders() -> Folders {
    if SUPPORTED {
        [menu_dir(), desktop_dir()]
    } else {
        [None, None]
    }
}

fn entry_paths(folders: &Folders, name: &str) -> Vec<PathBuf> {
    let file = file_name(name);
    folders
        .iter()
        .flatten()
        .map(|dir| dir.join(&file))
        .collect()
}

/// Changes the icon of the entries made for the instance; creates none. Returns
/// the changed ones and the first failure.
pub(super) fn refresh_icon(
    folders: &Folders,
    name: &str,
    dir: &Path,
    icon: Option<&Path>,
) -> (Vec<PathBuf>, Option<ShortcutError>) {
    let (mut changed, mut failure) = (Vec::new(), None);
    let mut paths = entry_paths(folders, name);
    paths.retain(|path| dir.to_str().is_some_and(|dir| owns(path, name, Some(dir))));
    let icon = icon_value(icon);
    for path in paths {
        // The mode of the file is kept
        let written = read(&path).and_then(|old| {
            let new = with_icon(&old, &icon);
            if new == old {
                return Ok(false);
            }
            musutils::fs::write_atomic(&path, new).map(|()| true)
        });
        match written {
            Ok(true) => changed.push(path),
            Ok(false) => {}
            Err(e) => {
                failure.get_or_insert_with(|| io(&path)(e));
            }
        }
    }
    (changed, failure)
}

/// Moves the entries made for `old` to the instance `new`, keeping the launcher and
/// what the user changed. Returns the written ones and the first failure.
pub(super) fn rename(
    folders: &Folders,
    (old, old_dir): (&str, &Path),
    (new, new_dir): (&str, &Path),
    icon: Option<&Path>,
) -> (Vec<PathBuf>, Option<ShortcutError>) {
    let (mut written, mut failure) = (Vec::new(), None);
    let (Some(old_dir), Some(dir)) = (old_dir.to_str(), new_dir.to_str()) else {
        return (written, failure);
    };
    let mut paths: Vec<_> = entry_paths(folders, old)
        .into_iter()
        .zip(entry_paths(folders, new))
        .collect();
    paths.retain(|(from, _)| owns(from, old, Some(old_dir)));
    if paths.is_empty() {
        return (written, failure);
    }
    if cfg!(windows)
        && let Err(e) = exec_path(new_dir)
    {
        return (written, Some(e));
    }
    let icon = icon_value(icon);
    for (from, to) in paths {
        // Names that differ only in case are one file on Windows
        let same = from == to
            || (cfg!(windows)
                && std::fs::canonicalize(&to)
                    .is_ok_and(|to| std::fs::canonicalize(&from).is_ok_and(|from| from == to)));
        let moved = (|| {
            if !same && to.symlink_metadata().is_ok() && !owns(&to, new, None) {
                return Err(ShortcutError::Foreign(to.clone()));
            }
            let text = read(&from).map_err(io(&from))?;
            let text = with_icon(&renamed(&text, (old, old_dir), (new, dir)), &icon);
            musutils::fs::write_atomic(&to, text).map_err(io(&to))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755))
                    .map_err(io(&to))?;
            }
            if !same {
                std::fs::remove_file(&from).map_err(io(&from))?;
            }
            Ok(())
        })();
        match moved {
            Ok(()) => written.push(to),
            Err(e) => {
                failure.get_or_insert(e);
            }
        }
    }
    (written, failure)
}

/// Removes the entries of an instance that was deleted. Failures are ignored.
pub(super) fn forget(folders: &Folders, name: &str, dir: &Path) {
    let Some(dir) = dir.to_str() else { return };
    for path in entry_paths(folders, name) {
        if owns(&path, name, Some(dir)) {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Instances {
    /// Adds the instance to the application menu, and with `desktop` to the desktop.
    /// `launcher` is the absolute path of the `rml` program. An instances directory other
    /// than the one of `paths.json` is named in the entry. Returns the written files.
    pub fn create_shortcut(
        &self,
        name: &str,
        launcher: &Path,
        desktop: bool,
    ) -> Result<Vec<PathBuf>, ShortcutError> {
        if !SUPPORTED {
            return Err(ShortcutError::Unsupported);
        }
        // The launcher finds a configured directory by itself
        let configured = crate::core::config::configured_instances_path()
            .is_ok_and(|path| musutils::fs::expand(path) == self.root());
        self.create_in(folders(), name, launcher, desktop, configured)
    }

    fn create_in(
        &self,
        folders: Folders,
        name: &str,
        launcher: &Path,
        desktop: bool,
        configured: bool,
    ) -> Result<Vec<PathBuf>, ShortcutError> {
        let [menu, on_desktop] = folders;
        let instance = self.get(name)?;
        let program = exec_path(launcher)?;
        let root = (!configured).then(|| exec_path(self.root())).transpose()?;
        let dir = if cfg!(windows) {
            exec_path(&instance.dir)?
        } else {
            instance
                .dir
                .to_str()
                .filter(|d| !d.contains(char::is_control))
                .ok_or_else(|| ShortcutError::Launcher(instance.dir.clone()))?
        };
        let menu_name = if cfg!(windows) { "Start menu" } else { "data" };
        let mut targets = vec![menu.ok_or(ShortcutError::NoDirectory(menu_name))?];
        if desktop {
            targets.push(
                on_desktop
                    .filter(|d| d.is_dir())
                    .ok_or(ShortcutError::NoDirectory("desktop"))?,
            );
        }
        let file = file_name(name);
        let targets: Vec<_> = targets.into_iter().map(|d| d.join(&file)).collect();
        // Both are checked before either is written
        if let Some(path) = targets
            .iter()
            .find(|p| p.symlink_metadata().is_ok() && !owns(p, name, None))
        {
            return Err(ShortcutError::Foreign(path.clone()));
        }
        let icon = self.icon_path(name)?;
        let text = entry(name, dir, program, root, icon.as_deref());
        for path in &targets {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(io(parent))?;
            }
            musutils::fs::write_atomic(path, &text).map_err(io(path))?;
            // Desktops start a file on the desktop only if it may be executed
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
                    .map_err(io(path))?;
            }
        }
        Ok(targets)
    }

    /// Removes the entries made for the instance and returns them.
    pub fn remove_shortcut(&self, name: &str) -> Result<Vec<PathBuf>, ShortcutError> {
        if !SUPPORTED {
            return Err(ShortcutError::Unsupported);
        }
        self.remove_in(&folders(), name)
    }

    fn remove_in(&self, folders: &Folders, name: &str) -> Result<Vec<PathBuf>, ShortcutError> {
        let instance = self.get(name)?;
        let dir = instance.dir.to_str();
        let mut removed = Vec::new();
        for path in entry_paths(folders, name) {
            if path.symlink_metadata().is_err() {
                continue;
            }
            // Made for an instance of this name elsewhere: not ours to remove
            if dir.is_none() || !owns(&path, name, dir) {
                return Err(ShortcutError::Foreign(path));
            }
            std::fs::remove_file(&path).map_err(io(&path))?;
            removed.push(path);
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extra::profiles::InstanceConfig;

    struct Place {
        temp: tempfile::TempDir,
        instances: Instances,
        folders: Folders,
        launcher: PathBuf,
    }

    impl Place {
        /// With directories of its own instead of those of the user.
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let folders = ["menu", "desktop"].map(|name| {
                let dir = temp.path().join(name);
                std::fs::create_dir(&dir).unwrap();
                Some(dir)
            });
            Self {
                instances: Instances::at(temp.path().join("my instances")),
                launcher: temp.path().join("rml"),
                folders,
                temp,
            }
        }

        fn instance(&self, name: &str) -> PathBuf {
            let config = InstanceConfig {
                version_id: Some("1.21.1".into()),
                ..Default::default()
            };
            let dir = self.instances.create(name, &config).unwrap().dir;
            std::fs::write(dir.join("icon.png"), png("own")).unwrap();
            dir
        }

        fn create(&self, name: &str) -> Result<Vec<PathBuf>, ShortcutError> {
            let folders = self.folders.clone();
            self.instances
                .create_in(folders, name, &self.launcher, true, false)
        }

        fn files(&self) -> Vec<String> {
            let dirs = self.folders.iter().flatten();
            dirs.flat_map(|dir| std::fs::read_dir(dir).unwrap())
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect()
        }
    }

    fn png(end: &str) -> Vec<u8> {
        let start = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x40\0\0\0\x40";
        [start, end.as_bytes()].concat()
    }

    #[test]
    fn shortcuts_are_created_and_removed() {
        let place = Place::new();
        let dir = place.instance("проба 日本");
        let written = place.create("проба 日本").unwrap();
        assert_eq!(written, entry_paths(&place.folders, "проба 日本"));
        for path in &written {
            assert!(owns(path, "проба 日本", dir.to_str()));
            assert!(!owns(path, "проба", None));
            assert!(!owns(path, "проба 日本", place.temp.path().to_str()));
        }
        assert_eq!(place.create("проба 日本").unwrap(), written);
        let remove = || place.instances.remove_in(&place.folders, "проба 日本");
        assert_eq!(remove().unwrap(), written);
        assert!(place.files().is_empty() && remove().unwrap().is_empty());

        place.create("проба 日本").unwrap();
        forget(&place.folders, "проба 日本", place.temp.path());
        assert_eq!(place.files().len(), 2);
        forget(&place.folders, "проба 日本", &dir);
        assert!(place.files().is_empty());
    }

    #[test]
    fn a_file_of_someone_else_is_not_touched() {
        let place = Place::new();
        let dir = place.instance("fun");
        let folders = &place.folders;
        let foreign = entry_paths(folders, "fun").pop().unwrap();
        std::fs::write(&foreign, "mine").unwrap();
        assert!(matches!(
            place.create("fun"),
            Err(ShortcutError::Foreign(path)) if path == foreign
        ));
        assert!(matches!(
            place.instances.remove_in(folders, "fun"),
            Err(ShortcutError::Foreign(_))
        ));
        forget(folders, "fun", &dir);
        let (changed, failure) = refresh_icon(folders, "fun", &dir, None);
        assert!(changed.is_empty() && failure.is_none());

        let other = place.instance("other");
        place.create("other").unwrap();
        let (moved, failure) = rename(folders, ("other", &other), ("fun", &dir), None);
        assert_eq!(moved, entry_paths(folders, "fun")[..1]);
        assert!(matches!(failure, Some(ShortcutError::Foreign(_))));
        assert_eq!(std::fs::read(&foreign).unwrap(), b"mine");
        assert!(!dir.join(".rml").exists());
    }

    #[test]
    fn shortcuts_follow_the_name_and_the_icon() {
        let place = Place::new();
        let folders = &place.folders;
        let old = place.instance("old one");
        place.create("old one").unwrap();
        let chosen = place.temp.path().join("chosen.png");
        std::fs::write(&chosen, png("chosen")).unwrap();
        let refresh = || refresh_icon(folders, "old one", &old, Some(&chosen));
        let (changed, failure) = refresh();
        assert!(failure.is_none());
        // On Windows they show the icon of the launcher
        let all = entry_paths(folders, "old one");
        assert_eq!(changed, if cfg!(windows) { Vec::new() } else { all });
        assert!(refresh().0.is_empty());

        // The last one differs only in case
        let mut from = ("old one", old);
        for name in ["Новая 日本", "новая 日本"] {
            let dir = place.instances.root().join(name);
            std::fs::rename(&from.1, &dir).unwrap();
            let (written, failure) =
                rename(folders, (from.0, &from.1), (name, &dir), Some(&chosen));
            assert!(failure.is_none(), "{failure:?}");
            assert_eq!(written, entry_paths(folders, name));
            assert!(written.iter().all(|path| owns(path, name, dir.to_str())));
            assert_eq!(place.files(), [file_name(name), file_name(name)]);
            from = (name, dir);
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_name_is_the_same_file_only_if_windows_says_so() {
        let place = Place::new();
        let folders = &place.folders;
        let old = place.instance("Straße");
        place.create("Straße").unwrap();
        let foreign = entry_paths(folders, "STRAẞE").remove(0);
        std::fs::write(&foreign, "mine").unwrap();
        let (written, failure) = rename(folders, ("Straße", &old), ("STRAẞE", &old), None);
        assert_eq!(written, entry_paths(folders, "STRAẞE")[1..]);
        assert!(matches!(failure, Some(ShortcutError::Foreign(_))));
        assert_eq!(std::fs::read(&foreign).unwrap(), b"mine");
    }

    #[cfg(windows)]
    #[test]
    fn a_shortcut_is_not_moved_to_a_folder_that_windows_cannot_open() {
        let place = Place::new();
        let folders = &place.folders;
        let old = place.instance("fun");
        let before = std::fs::read(&place.create("fun").unwrap()[0]).unwrap();
        let long = place.temp.path().join("d".repeat(260));
        let (written, failure) = rename(folders, ("fun", &old), ("new", &long), None);
        assert!(written.is_empty() && matches!(failure, Some(ShortcutError::Launcher(_))));
        let kept = std::fs::read(&entry_paths(folders, "fun")[0]).unwrap();
        assert_eq!(kept, before);
    }
}
