//! The files of an instance that belong to a snapshot. Links are never followed.

use std::path::{Component, Path, PathBuf};

use super::error::SnapshotError;
use crate::core::config::Paths;
use crate::extra::profiles::{DEFAULT_INSTANCE_FILE, load_instance};

const DIRECTORIES: [&str; 4] = ["config", "mods", "resourcepacks", "shaderpacks"];
// The website session of Ely.by, wherever it was put
const SESSION_FILE: &str = "ely-site.json";

pub(super) enum Found {
    File(PathBuf),
    Link { link: String, dir: bool },
}

fn is_root_file(name: &str) -> bool {
    name == DEFAULT_INSTANCE_FILE || (name.starts_with("options") && name.ends_with(".txt"))
}

/// Whether a stored path may be written or removed: a plain relative path inside
/// the parts of an instance that snapshots cover.
pub(super) fn is_covered(relative: &str) -> bool {
    let plain = relative.split('/').all(|part| {
        let mut components = Path::new(part).components();
        matches!(components.next(), Some(Component::Normal(name)) if name == part)
            && components.next().is_none()
            && !part.contains('\0')
    });
    let first = relative.split('/').next().unwrap_or_default();
    plain && (DIRECTORIES.contains(&first) || (first == relative && is_root_file(first)))
}

/// Account directories inside the instance, which hold tokens.
fn private_dirs(dir: &Path) -> Vec<PathBuf> {
    let own = load_instance(&dir.join(DEFAULT_INSTANCE_FILE))
        .ok()
        .and_then(|config| config.resolved_in(dir).auth_path);
    let shared = Paths::load().ok().map(|paths| paths.auth_pathbuf());
    let Ok(root) = dir.canonicalize() else {
        return Vec::new();
    };
    own.into_iter()
        .chain(shared)
        .filter_map(|path| musutils::fs::expand(path).canonicalize().ok())
        .filter_map(|path| path.strip_prefix(&root).ok().map(Path::to_path_buf))
        .flat_map(|inside| {
            if inside.as_os_str().is_empty() {
                vec![dir.join("ely"), dir.join("ms")]
            } else {
                vec![dir.join(inside)]
            }
        })
        .collect()
}

fn visit(
    path: &Path,
    relative: String,
    private: &[PathBuf],
    out: &mut Vec<(String, Found)>,
) -> Result<(), SnapshotError> {
    if private.iter().any(|p| path.starts_with(p)) {
        return Ok(());
    }
    let kind = path
        .symlink_metadata()
        .map_err(SnapshotError::io(path))?
        .file_type();
    if kind.is_symlink() {
        let link = std::fs::read_link(path).map_err(SnapshotError::io(path))?;
        let link = link
            .into_os_string()
            .into_string()
            .map_err(|_| SnapshotError::UnsupportedName(path.to_path_buf()))?;
        let dir = path.is_dir();
        out.push((relative, Found::Link { link, dir }));
    } else if kind.is_dir() {
        for entry in std::fs::read_dir(path).map_err(SnapshotError::io(path))? {
            let entry = entry.map_err(SnapshotError::io(path))?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| SnapshotError::UnsupportedName(entry.path()))?;
            if name != SESSION_FILE {
                visit(&entry.path(), format!("{relative}/{name}"), private, out)?;
            }
        }
    } else if kind.is_file() {
        out.push((relative, Found::File(path.to_path_buf())));
    }
    // Sockets and pipes are left alone: reading them would block
    Ok(())
}

pub(super) fn scan(dir: &Path) -> Result<Vec<(String, Found)>, SnapshotError> {
    let private = private_dirs(dir);
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(SnapshotError::io(dir))? {
        let entry = entry.map_err(SnapshotError::io(dir))?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if DIRECTORIES.contains(&name.as_str()) || is_root_file(&name) {
            visit(&entry.path(), name, &private, &mut out)?;
        }
    }
    Ok(out)
}
