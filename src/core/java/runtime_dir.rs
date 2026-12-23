use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::core::version::{ErrorType, with_path};

// Written last: a runtime directory with it is complete
pub(crate) const VERSION_FILE: &str = ".version";
pub(crate) const MANIFEST_FILE: &str = ".manifest.json";

const PART_MAX_IDLE: Duration = Duration::from_secs(60);

// The component comes from version files and FFI callers and becomes a directory name
pub(crate) fn component_dir(runtime_path: &Path, component: &str) -> Option<PathBuf> {
    let valid = !component.is_empty()
        && component != "."
        && component != ".."
        && component
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    valid.then(|| runtime_path.join(component))
}

// Paths from manifests and archives must stay inside the runtime directory
pub(crate) fn safe_join(dir: &Path, rel: impl AsRef<Path>) -> Option<PathBuf> {
    // Split first: `bin/C:java` becomes `C:java`, a path on another drive
    let rel: PathBuf = rel.as_ref().components().collect();
    let normal = rel.components().all(|c| matches!(c, Component::Normal(_)));
    (normal && !rel.as_os_str().is_empty()).then(|| dir.join(rel))
}

// Writes follow links, and a chain of links can lead outside the runtime directory: nothing is
// written under a link
pub(crate) fn path_outside_links(dir: &Path, rel: impl AsRef<Path>) -> Option<PathBuf> {
    let path = safe_join(dir, rel)?;
    let mut parents = path.ancestors().skip(1).take_while(|p| *p != dir);
    (!parents.any(Path::is_symlink)).then_some(path)
}

// An old link in place of the entry is removed too
pub(crate) fn entry_path(dir: &Path, rel: impl AsRef<Path>) -> Option<PathBuf> {
    let path = path_outside_links(dir, rel)?;
    if path.is_symlink() {
        std::fs::remove_file(&path).ok()?;
    }
    Some(path)
}

// A link target counts from the link's directory and must not leave the runtime directory either
pub(crate) fn link_stays_inside(link: &Path, target: &Path) -> bool {
    let mut depth = link.components().count().saturating_sub(1);
    let mut named = false;
    for c in target.components() {
        match c {
            Component::Normal(_) => named = true,
            Component::CurDir => {}
            // After a name `..` is unpredictable: the name can be a link too
            Component::ParentDir if depth > 0 && !named => depth -= 1,
            _ => return false,
        }
    }
    true
}

pub(crate) fn is_installed(dir: &Path, version: &str) -> bool {
    std::fs::read_to_string(dir.join(VERSION_FILE)).is_ok_and(|v| v == version)
}

// Removed before an install, so a half-updated runtime is never found
pub(crate) fn forget_version(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(VERSION_FILE));
    let _ = std::fs::remove_file(dir.join(MANIFEST_FILE));
}

// Left by killed downloads, running ones are written to more often than `PART_MAX_IDLE`
pub(crate) fn remove_abandoned_parts(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            remove_abandoned_parts(&path);
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with('.') || !name.contains(".part-") {
            continue;
        }
        // On Windows the time in `entry.metadata()` stands still while the file is open
        let idle = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok());
        if idle.is_some_and(|t| t > PART_MAX_IDLE) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

pub(crate) fn write_version(dir: &Path, version: &str) -> Result<(), ErrorType> {
    let path = dir.join(VERSION_FILE);
    // Atomic: replaces a link with this name instead of writing to its target
    musutils::fs::write_atomic(&path, version).map_err(with_path(&path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_dir_rejects_paths() {
        let root = Path::new("runtime");
        assert!(component_dir(root, "java-runtime-delta").is_some());
        assert!(component_dir(root, "").is_none());
        assert!(component_dir(root, "..").is_none());
        assert!(component_dir(root, "../x").is_none());
        assert!(component_dir(root, "a/b").is_none());
        assert!(component_dir(root, "a\\b").is_none());
    }

    #[test]
    fn remove_abandoned_parts_keeps_files_and_running_downloads() {
        let dir = std::env::temp_dir().join(format!("rmlib_parts_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        let abandoned = dir.join("bin/.java.part-1-0");
        let running = dir.join("bin/.java.part-2-0");
        let java = dir.join("bin/java");
        let downloader = crate::core::download::temp_file(&dir.join("bin"), false)
            .unwrap()
            .into_temp_path()
            .keep()
            .unwrap();
        let hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
        for path in [&abandoned, &running, &java] {
            std::fs::write(path, b"java").unwrap();
        }
        for path in [&abandoned, &downloader, &java] {
            let file = std::fs::File::options().write(true).open(path).unwrap();
            file.set_modified(hour_ago).unwrap();
        }

        remove_abandoned_parts(&dir);

        assert!(!abandoned.exists());
        assert!(!downloader.exists());
        assert!(running.exists());
        assert!(java.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn safe_join_keeps_paths_inside() {
        let dir = Path::new("runtime");
        assert_eq!(
            safe_join(dir, "bin/java"),
            Some(Path::new("runtime").join("bin/java"))
        );
        assert!(safe_join(dir, "../java").is_none());
        assert!(safe_join(dir, "bin/../../java").is_none());
        assert!(safe_join(dir, "/etc/passwd").is_none());
        assert!(safe_join(dir, "").is_none());
    }

    #[cfg(windows)]
    #[test]
    fn safe_join_knows_windows_paths() {
        let dir = Path::new("runtime");
        assert!(safe_join(dir, "bin/C:java").is_none());
        assert!(safe_join(dir, "bin/D:/java").is_none());
        let path = safe_join(dir, "bin/java").unwrap();
        assert_eq!(path.to_str(), Some("runtime\\bin\\java"));
    }

    #[test]
    fn link_stays_inside_checks_the_target() {
        let link = Path::new("legal/java.desktop/LICENSE");
        assert!(link_stays_inside(link, Path::new("../java.base/LICENSE")));
        assert!(link_stays_inside(
            Path::new("bin/java"),
            Path::new("java-real")
        ));
        assert!(!link_stays_inside(
            Path::new("bin/java"),
            Path::new("../../etc")
        ));
        assert!(!link_stays_inside(
            Path::new("bin/java"),
            Path::new("/etc/passwd")
        ));
        assert!(!link_stays_inside(
            Path::new("bin/java"),
            Path::new("link/../../java")
        ));
    }

    #[cfg(unix)]
    #[test]
    fn entry_path_does_not_follow_links() {
        let root = std::env::temp_dir().join(format!("rmlib_entry_path_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (dir, outside) = (root.join("runtime"), root.join("outside"));
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink("../outside", dir.join("lib")).unwrap();

        assert_eq!(entry_path(&dir, "bin/java"), Some(dir.join("bin/java")));
        assert!(entry_path(&dir, "lib/a.txt").is_none());
        assert!(entry_path(&dir, "lib/new/a.txt").is_none());

        assert_eq!(entry_path(&dir, "lib"), Some(dir.join("lib")));
        assert!(!dir.join("lib").is_symlink());
        assert!(outside.is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn write_version_replaces_a_link() {
        let dir = std::env::temp_dir().join(format!("rmlib_version_link_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("java"), b"java").unwrap();
        std::os::unix::fs::symlink("java", dir.join(VERSION_FILE)).unwrap();

        write_version(&dir, "21.0.1").unwrap();

        assert!(is_installed(&dir, "21.0.1"));
        assert_eq!(std::fs::read(dir.join("java")).unwrap(), b"java");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
