//! Icons of instances and servers: PNG files in the `icons` directory of the
//! config directory, named by their file stem. rmlib ships none.

use std::path::{Path, PathBuf};

use crate::core::config::APP_NAME;

/// The icon of what has none of its own.
pub const UNKNOWN: &str = "unknown";

/// Where the icons are. It may be absent.
pub fn icons_dir() -> PathBuf {
    musutils::fs::config::config_dir(APP_NAME).join("icons")
}

/// Whether `name` can be the file stem of an icon.
pub fn is_icon_name(name: &str) -> bool {
    crate::core::safe_name(name) && !name.starts_with('.') && !name.contains(char::is_control)
}

/// Sorted names of the icons; empty if the directory is absent or unreadable.
pub fn names() -> Vec<String> {
    names_in(&icons_dir())
}

/// [`names`] of another directory.
pub fn names_in(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().into_string().ok()?;
            let name = file.strip_suffix(".png")?;
            (is_icon_name(name) && entry.path().is_file()).then(|| name.to_string())
        })
        .collect();
    names.sort();
    names
}

/// The file of the icon `name`, if there is one.
pub fn find(name: &str) -> Option<PathBuf> {
    find_in(&icons_dir(), name)
}

/// [`find`] in another directory.
pub fn find_in(dir: &Path, name: &str) -> Option<PathBuf> {
    if !is_icon_name(name) {
        return None;
    }
    Some(dir.join(format!("{name}.png"))).filter(|path| path.is_file())
}

/// The picture to show: the `chosen` icon, else the file `own`, else [`UNKNOWN`].
/// A file that is missing is passed over.
pub fn resolve(chosen: Option<&str>, own: Option<&Path>) -> Option<PathBuf> {
    resolve_in(&icons_dir(), chosen, own)
}

/// [`resolve`] with the icons of another directory.
pub fn resolve_in(dir: &Path, chosen: Option<&str>, own: Option<&Path>) -> Option<PathBuf> {
    chosen
        .and_then(|name| find_in(dir, name))
        .or_else(|| own.filter(|path| path.is_file()).map(Path::to_path_buf))
        .or_else(|| find_in(dir, UNKNOWN))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_file_stems() {
        for good in ["unknown", "my icon", "a.b", "ы"] {
            assert!(is_icon_name(good), "{good:?}");
        }
        for bad in ["", ".", "..", ".x", "a/b", "a\\b", "c:x", "a\nb", "a\0"] {
            assert!(!is_icon_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn listing_and_fallback_order() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("icons");
        assert!(names_in(&dir).is_empty());
        assert_eq!(resolve_in(&dir, Some("a"), None), None);

        std::fs::create_dir_all(dir.join("folder.png")).unwrap();
        for file in ["b.png", "a.png", ".hidden.png", "note.txt"] {
            std::fs::write(dir.join(file), b"").unwrap();
        }
        assert_eq!(names_in(&dir), ["a", "b"]);

        let own = temp.path().join("own.png");
        let resolve = |chosen| resolve_in(&dir, chosen, Some(&own));
        assert_eq!(resolve(Some("missing")), None);
        std::fs::write(dir.join("unknown.png"), b"").unwrap();
        assert_eq!(resolve(None), Some(dir.join("unknown.png")));
        std::fs::write(&own, b"").unwrap();
        assert_eq!(resolve(None), Some(own.clone()));
        assert_eq!(resolve(Some("missing")), Some(own.clone()));
        assert_eq!(resolve(Some("../own")), Some(own.clone()));
        assert_eq!(resolve(Some("a")), Some(dir.join("a.png")));
    }
}
