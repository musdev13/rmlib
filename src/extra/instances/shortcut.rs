//! Desktop entries that start an instance, following the freedesktop.org Desktop
//! Entry Specification. Only entries marked as made for the instance are
//! replaced or removed.

use std::fmt;
use std::path::{Path, PathBuf};

use super::error::InstanceError;
use super::store::Instances;

const INSTANCE_KEY: &str = "X-RML-Instance=";
const DIR_KEY: &str = "X-RML-Instance-Dir=";
// File names are limited to 255 bytes
const MAX_SLUG: usize = 200;
/// The icon of an entry of an instance that has none.
const THEME_ICON: &str = "applications-games";

const SUPPORTED: bool = cfg!(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android"
    ))
));

#[derive(Debug)]
#[non_exhaustive]
pub enum ShortcutError {
    Instance(InstanceError),
    /// Desktop entries are a feature of Linux and BSD desktops.
    Unsupported,
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// A file with the name of the entry that was not made for this instance.
    Foreign(PathBuf),
    /// The path of the launcher cannot be written in a desktop entry.
    Launcher(PathBuf),
    /// No home directory, or no desktop directory.
    NoDirectory(&'static str),
}

impl fmt::Display for ShortcutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShortcutError::Instance(e) => write!(f, "{e}"),
            ShortcutError::Unsupported => {
                f.write_str("shortcuts are not supported on this system (Linux and BSD only)")
            }
            ShortcutError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            ShortcutError::Foreign(path) => write!(
                f,
                "{} was not made for this instance: not touched",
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

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

fn xdg(variable: &str, fallback: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        // The specification asks to ignore relative paths
        .filter(|p| p.is_absolute())
        .or_else(|| home().map(|home| home.join(fallback)))
}

fn menu_dir() -> Option<PathBuf> {
    Some(xdg("XDG_DATA_HOME", ".local/share")?.join("applications"))
}

/// The desktop directory named in `user-dirs.dirs`, else `~/Desktop`.
fn desktop_dir() -> Option<PathBuf> {
    let home = home()?;
    let named = xdg("XDG_CONFIG_HOME", ".config")
        .and_then(|config| std::fs::read_to_string(config.join("user-dirs.dirs")).ok())
        .and_then(|text| {
            text.lines().rev().find_map(|line| {
                let value = line.trim().strip_prefix("XDG_DESKTOP_DIR=")?;
                let value = value.strip_prefix('"')?.strip_suffix('"')?;
                Some(match value.strip_prefix("$HOME") {
                    Some(rest) => home.join(rest.trim_start_matches('/')),
                    None => PathBuf::from(value),
                })
            })
        });
    match named {
        // `$HOME/` means that there is no desktop directory
        Some(dir) if dir == home || !dir.is_absolute() => None,
        Some(dir) => Some(dir),
        None => Some(home.join("Desktop")),
    }
}

/// `rml-instance-<name>.desktop`, different for different names.
fn file_name(name: &str) -> String {
    let mut slug = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' {
            slug.push(char::from(byte));
        } else {
            slug.push_str(&format!("_{byte:02x}"));
        }
    }
    if slug.len() > MAX_SLUG {
        use sha1::Digest as _;
        let hash = sha1::Sha1::digest(name.as_bytes());
        let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        slug.truncate(MAX_SLUG - 41);
        slug = format!("{slug}-{hex}");
    }
    format!("rml-instance-{slug}.desktop")
}

/// One argument of `Exec`: quoted if it must be, field codes disarmed.
fn exec_argument(argument: &str) -> String {
    const RESERVED: &str = " \t\n\"'\\><~|&;$*?#()`";
    let argument = argument.replace('%', "%%");
    if !argument.is_empty() && !argument.chars().any(|c| RESERVED.contains(c)) {
        return argument;
    }
    let mut quoted = String::from("\"");
    for c in argument.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

/// The escape of every string value, applied after the quoting of `Exec`.
fn value(text: &str) -> String {
    text.replace('\\', "\\\\")
}

/// The value of `Icon`: the path of the picture, else one of the icon theme.
fn icon_value(icon: Option<&Path>) -> String {
    icon.filter(|p| p.is_absolute())
        .and_then(Path::to_str)
        .filter(|p| !p.contains(char::is_control))
        .map_or_else(|| THEME_ICON.to_string(), value)
}

/// The entry `text` with another `Icon` in its main group.
fn with_icon(text: &str, icon: &str) -> String {
    let line = format!("Icon={icon}\n");
    let mut out = String::new();
    let (mut main, mut done) = (false, false);
    for old in text.split_inclusive('\n') {
        if old.starts_with('[') {
            // A group without the key gets it at its end
            if main && !done {
                out.push_str(&line);
                done = true;
            }
            main = old.trim_end() == "[Desktop Entry]";
        }
        if main && old.starts_with("Icon=") {
            if !done {
                out.push_str(&line);
                done = true;
            }
        } else {
            out.push_str(old);
        }
    }
    if main && !done {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&line);
    }
    out
}

/// `root` is given when it is not the configured instances directory.
fn entry(name: &str, dir: &str, launcher: &str, root: Option<&str>, icon: Option<&Path>) -> String {
    let mut command = vec![launcher, "run", "--instance-name", name];
    if let Some(root) = root {
        command.extend(["--instances", root]);
    }
    let exec = command
        .into_iter()
        .map(exec_argument)
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nComment={}\nExec={}\nIcon={}\n\
         Terminal=false\nCategories=Game;\n{INSTANCE_KEY}{}\n{DIR_KEY}{}\n",
        value(name),
        value(&format!("Play the Minecraft instance {name}")),
        value(&exec),
        icon_value(icon),
        value(name),
        value(dir),
    )
}

/// The text of `path` if a desktop entry can carry it as the launcher or its argument.
fn exec_path(path: &Path) -> Result<&str, ShortcutError> {
    path.to_str()
        .filter(|p| path.is_absolute() && !p.contains('=') && !p.contains(char::is_control))
        .ok_or_else(|| ShortcutError::Launcher(path.to_path_buf()))
}

/// Whether the entry at `path` was made for the instance `name` in `dir`.
fn owns(path: &Path, name: &str, dir: Option<&str>) -> bool {
    // A link could point at any file
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let has = |key: &str, wanted: &str| {
        let line = format!("{key}{}", value(wanted));
        text.lines().any(|l| l == line)
    };
    has(INSTANCE_KEY, name) && dir.is_none_or(|dir| has(DIR_KEY, dir))
}

fn entry_paths(name: &str) -> Vec<PathBuf> {
    let file = file_name(name);
    [menu_dir(), desktop_dir()]
        .into_iter()
        .flatten()
        .map(|dir| dir.join(&file))
        .collect()
}

/// Changes the icon of the entries made for the instance; creates none. Returns
/// the changed ones and the first failure.
pub(super) fn refresh_icon(
    name: &str,
    dir: &Path,
    icon: Option<&Path>,
) -> (Vec<PathBuf>, Option<ShortcutError>) {
    let (mut changed, mut failure) = (Vec::new(), None);
    let Some(dir) = dir.to_str().filter(|_| SUPPORTED) else {
        return (changed, failure);
    };
    let icon = icon_value(icon);
    for path in entry_paths(name) {
        if !owns(&path, name, Some(dir)) {
            continue;
        }
        // The mode of the file is kept
        let written = std::fs::read_to_string(&path).and_then(|old| {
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
    (old, old_dir): (&str, &Path),
    (new, new_dir): (&str, &Path),
    icon: Option<&Path>,
) -> (Vec<PathBuf>, Option<ShortcutError>) {
    let (mut written, mut failure) = (Vec::new(), None);
    let (Some(old_dir), Some(new_dir)) = (old_dir.to_str(), new_dir.to_str()) else {
        return (written, failure);
    };
    if !SUPPORTED {
        return (written, failure);
    }
    let icon = icon_value(icon);
    for (from, to) in entry_paths(old).into_iter().zip(entry_paths(new)) {
        if !owns(&from, old, Some(old_dir)) {
            continue;
        }
        let moved = (|| {
            if from != to && to.symlink_metadata().is_ok() && !owns(&to, new, None) {
                return Err(ShortcutError::Foreign(to.clone()));
            }
            let text = std::fs::read_to_string(&from).map_err(io(&from))?;
            let text = with_icon(&renamed(&text, (old, old_dir), (new, new_dir)), &icon);
            musutils::fs::write_atomic(&to, text).map_err(io(&to))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755))
                    .map_err(io(&to))?;
            }
            if from != to {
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

/// The entry `text` with the name and directory of `new` where it has those of `old`.
fn renamed(text: &str, (old, old_dir): (&str, &str), (new, new_dir): (&str, &str)) -> String {
    let comment = |name: &str| value(&format!("Play the Minecraft instance {name}"));
    let argument = |name: &str| format!(" --instance-name {}", value(&exec_argument(name)));
    let lines = [
        (
            format!("Name={}", value(old)),
            format!("Name={}", value(new)),
        ),
        (
            format!("Comment={}", comment(old)),
            format!("Comment={}", comment(new)),
        ),
        (
            format!("{INSTANCE_KEY}{}", value(old)),
            format!("{INSTANCE_KEY}{}", value(new)),
        ),
        (
            format!("{DIR_KEY}{}", value(old_dir)),
            format!("{DIR_KEY}{}", value(new_dir)),
        ),
    ];
    text.split_inclusive('\n')
        .map(|full| {
            let line = full.trim_end_matches('\n');
            let end = &full[line.len()..];
            if line.starts_with("Exec=") {
                return format!("{}{end}", line.replacen(&argument(old), &argument(new), 1));
            }
            let found = lines.iter().find(|(from, _)| from == line);
            format!("{}{end}", found.map_or(line, |(_, to)| to))
        })
        .collect()
}

/// Removes the entries of an instance that was deleted. Failures are ignored.
pub(super) fn forget(name: &str, dir: &Path) {
    if !SUPPORTED {
        return;
    }
    let Some(dir) = dir.to_str() else { return };
    for path in entry_paths(name) {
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
        let instance = self.get(name)?;
        let program = exec_path(launcher)?;
        // The launcher finds a configured directory by itself
        let configured = crate::core::config::configured_instances_path()
            .is_ok_and(|path| musutils::fs::expand(path) == self.root());
        let root = (!configured).then(|| exec_path(self.root())).transpose()?;
        let dir = instance
            .dir
            .to_str()
            .filter(|d| !d.contains(char::is_control))
            .ok_or_else(|| ShortcutError::Launcher(instance.dir.clone()))?;
        let mut targets = vec![menu_dir().ok_or(ShortcutError::NoDirectory("data"))?];
        if desktop {
            targets.push(
                desktop_dir()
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
        let instance = self.get(name)?;
        let dir = instance.dir.to_str();
        let mut removed = Vec::new();
        for path in entry_paths(name) {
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

    #[test]
    fn file_names_differ_and_fit() {
        assert_eq!(file_name("fun"), "rml-instance-fun.desktop");
        assert_eq!(file_name("a b.c_d"), "rml-instance-a_20b_2ec_5fd.desktop");
        let long = "ы".repeat(64);
        let other = format!("{}a", "ы".repeat(63));
        assert!(file_name(&long).len() <= 255);
        assert_ne!(file_name(&long), file_name(&other));
    }

    #[test]
    fn entries_start_the_instance_with_run() {
        let exec = |name, root| {
            entry(name, "/i/x", "/usr/bin/rml", root, None)
                .lines()
                .find_map(|l| l.strip_prefix("Exec=").map(str::to_string))
                .unwrap()
        };
        assert_eq!(exec("fun", None), "/usr/bin/rml run --instance-name fun");
        assert_eq!(
            exec("my pack", Some("/mnt/my games")),
            "/usr/bin/rml run --instance-name \"my pack\" --instances \"/mnt/my games\""
        );
    }

    #[test]
    fn only_the_icon_of_the_main_group_is_replaced() {
        assert_eq!(icon_value(None), THEME_ICON);
        assert_eq!(icon_value(Some(Path::new("relative.png"))), THEME_ICON);
        assert_eq!(icon_value(Some(Path::new("/a\nb.png"))), THEME_ICON);
        #[cfg(unix)]
        assert_eq!(icon_value(Some(Path::new("/a\\b.png"))), "/a\\\\b.png");
        let text = "[Desktop Entry]\nIcon=old\nName=x\n[Desktop Action a]\nIcon=other\n";
        assert_eq!(with_icon(text, "new"), text.replace("=old", "=new"));
        assert_eq!(
            with_icon("[Desktop Entry]\nName=x", "new"),
            "[Desktop Entry]\nName=x\nIcon=new\n"
        );
    }

    #[test]
    fn exec_is_quoted_twice() {
        assert_eq!(exec_argument("/usr/bin/rml"), "/usr/bin/rml");
        assert_eq!(exec_argument("50%"), "50%%");
        assert_eq!(exec_argument("a b"), "\"a b\"");
        assert_eq!(exec_argument("a$`b"), "\"a\\$\\`b\"");
        // A literal backslash takes four in the file
        assert_eq!(value(&exec_argument("a\\b")), "\"a\\\\\\\\b\"");
    }
}
