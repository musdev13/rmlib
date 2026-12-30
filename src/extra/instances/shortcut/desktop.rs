//! Desktop entries, following the freedesktop.org Desktop Entry Specification.

use std::path::{Path, PathBuf};

use super::ShortcutError;

pub(super) use std::fs::read_to_string as read;

const INSTANCE_KEY: &str = "X-RML-Instance=";
const DIR_KEY: &str = "X-RML-Instance-Dir=";
// File names are limited to 255 bytes
const MAX_SLUG: usize = 200;
/// The icon of an entry of an instance that has none.
const THEME_ICON: &str = "applications-games";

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

pub(super) fn menu_dir() -> Option<PathBuf> {
    Some(xdg("XDG_DATA_HOME", ".local/share")?.join("applications"))
}

/// The desktop directory named in `user-dirs.dirs`, else `~/Desktop`.
pub(super) fn desktop_dir() -> Option<PathBuf> {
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
pub(super) fn file_name(name: &str) -> String {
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
pub(super) fn icon_value(icon: Option<&Path>) -> String {
    icon.filter(|p| p.is_absolute())
        .and_then(Path::to_str)
        .filter(|p| !p.contains(char::is_control))
        .map_or_else(|| THEME_ICON.to_string(), value)
}

/// The entry `text` with another `Icon` in its main group.
pub(super) fn with_icon(text: &str, icon: &str) -> String {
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
pub(super) fn entry(
    name: &str,
    dir: &str,
    launcher: &str,
    root: Option<&str>,
    icon: Option<&Path>,
) -> String {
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
pub(super) fn exec_path(path: &Path) -> Result<&str, ShortcutError> {
    path.to_str()
        .filter(|p| path.is_absolute() && !p.contains('=') && !p.contains(char::is_control))
        .ok_or_else(|| ShortcutError::Launcher(path.to_path_buf()))
}

/// Whether the entry at `path` was made for the instance `name` in `dir`.
pub(super) fn owns(path: &Path, name: &str, dir: Option<&str>) -> bool {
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

/// The entry `text` with the name and directory of `new` where it has those of `old`.
pub(super) fn renamed(
    text: &str,
    (old, old_dir): (&str, &str),
    (new, new_dir): (&str, &str),
) -> String {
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
