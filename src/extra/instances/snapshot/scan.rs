//! The files of an instance that belong to a snapshot. Links are never followed.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use super::error::SnapshotError;
use crate::core::config::Paths;
use crate::extra::profiles::{DEFAULT_INSTANCE_FILE, load_instance};

const DIRECTORIES: [&str; 7] = [
    "config",
    "mods",
    "resourcepacks",
    "shaderpacks",
    "defaultconfigs",
    "kubejs",
    "scripts",
];
pub(crate) const PACK_FILE: &str = "rml-pack.json";
/// 0 knows neither the last three directories nor the files of a pack.
pub(super) const COVERAGE: u32 = 1;
const FIRST_DIRECTORIES: usize = 4;
/// What neither a snapshot nor a modpack may touch: worlds, records and accounts.
const PRIVATE: [&str; 12] = [
    ".rml",
    "saves",
    "logs",
    "screenshots",
    "crash-reports",
    "backups",
    "rml-backups",
    "rml-playtime",
    DEFAULT_INSTANCE_FILE,
    PACK_FILE,
    "ely",
    "ms",
];
// The website session of Ely.by, wherever it was put
const SESSION_FILE: &str = "ely-site.json";

pub(super) enum Found {
    File(PathBuf),
    Link { link: String, dir: bool },
}

fn is_root_file(path: &str) -> bool {
    path == DEFAULT_INSTANCE_FILE
        || path == PACK_FILE
        || (path.starts_with("options") && path.ends_with(".txt") && !path.contains('/'))
}

fn first(relative: &str) -> &str {
    relative.split('/').next().unwrap_or_default()
}

/// A relative path that cannot lead out of the instance.
fn is_plain(relative: &str) -> bool {
    relative.split('/').all(|part| {
        let mut components = Path::new(part).components();
        matches!(components.next(), Some(Component::Normal(name)) if name == part)
            && components.next().is_none()
            && !part.contains('\0')
    })
}

fn is_open(relative: &str) -> bool {
    // Windows drops dots and spaces at the end of a name
    let first = first(relative).trim_end_matches(['.', ' ']);
    is_plain(relative)
        && !relative
            .split('/')
            .any(|part| part.eq_ignore_ascii_case(SESSION_FILE))
        && !PRIVATE.iter().any(|name| name.eq_ignore_ascii_case(first))
}

#[cfg(feature = "modrinth")]
pub(crate) fn is_pack_path(relative: &str) -> bool {
    is_open(relative) && crate::core::safe_relative(relative)
}

/// Whether a stored path may be written or removed: a plain relative path inside
/// the parts of an instance that snapshots cover.
pub(super) fn is_covered(relative: &str) -> bool {
    is_open(relative) || (is_plain(relative) && is_root_file(relative))
}

/// Of other files a snapshot holds only those of its pack.
pub(super) fn was_covered(relative: &str, coverage: u32) -> bool {
    let known = match coverage {
        0 => &DIRECTORIES[..FIRST_DIRECTORIES],
        _ => &DIRECTORIES[..],
    };
    known.contains(&first(relative))
        || (is_root_file(relative) && (coverage > 0 || relative != PACK_FILE))
}

/// The name of a mod or pack once it is disabled, or enabled again.
fn other_name(path: &str) -> Option<String> {
    let enabled = path.strip_suffix(".disabled");
    let extension = Path::new(enabled.unwrap_or(path)).extension();
    let known = |e: &OsStr| e.eq_ignore_ascii_case("jar") || e.eq_ignore_ascii_case("zip");
    extension.is_some_and(known).then(|| match enabled {
        Some(enabled) => enabled.to_string(),
        None => format!("{path}.disabled"),
    })
}

/// Whether `A` and `a` are one file in the instance `dir`.
pub(crate) fn ignores_case(dir: &Path) -> bool {
    let exists = |name: &str| dir.join(name).symlink_metadata().is_ok();
    exists(".RML") || exists(&DEFAULT_INSTANCE_FILE.to_uppercase())
}

/// With their SHA-1. One that can be disabled is listed under both names.
pub(super) fn pack_files(dir: &Path) -> BTreeMap<String, String> {
    #[derive(serde::Deserialize)]
    struct File {
        path: String,
        #[serde(default)]
        sha1: String,
    }
    #[derive(serde::Deserialize)]
    struct Listed {
        files: Vec<File>,
        overrides: BTreeMap<String, String>,
    }
    let listed = std::fs::read(dir.join(PACK_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Listed>(&bytes).ok());
    let Some(listed) = listed else {
        return BTreeMap::new();
    };
    let files = listed.files.into_iter().map(|file| (file.path, file.sha1));
    files
        .chain(listed.overrides)
        .flat_map(|(path, sha1)| {
            let other = other_name(&path).map(|other| (other, sha1.clone()));
            [Some((path, sha1)), other].into_iter().flatten()
        })
        .collect()
}

fn is_inside(dir: &Path, relative: &str) -> bool {
    let mut path = dir.to_path_buf();
    let mut parts: Vec<&str> = relative.split('/').collect();
    parts.pop();
    parts.into_iter().all(|part| {
        path.push(part);
        path.symlink_metadata().is_ok_and(|m| m.is_dir())
    })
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
            if !name.eq_ignore_ascii_case(SESSION_FILE) {
                visit(&entry.path(), format!("{relative}/{name}"), private, out)?;
            }
        }
    } else if kind.is_file() {
        out.push((relative, Found::File(path.to_path_buf())));
    }
    // Sockets and pipes are left alone: reading them would block
    Ok(())
}

pub(super) fn scan(dir: &Path, also: &[String]) -> Result<Vec<(String, Found)>, SnapshotError> {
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
    let ignores_case = ignores_case(dir);
    let key = |path: &str| match ignores_case {
        true => path.to_lowercase(),
        false => path.to_string(),
    };
    let mut seen: HashSet<String> = out.iter().map(|(path, _)| key(path)).collect();
    for relative in also.iter().cloned().chain(pack_files(dir).into_keys()) {
        if !is_open(&relative) || !seen.insert(key(&relative)) {
            continue;
        }
        let path = dir.join(&relative);
        let kind = path.symlink_metadata().map(|m| m.file_type());
        if is_inside(dir, &relative) && kind.is_ok_and(|kind| !kind.is_dir()) {
            visit(&path, relative, &private, &mut out)?;
        }
    }
    Ok(out)
}
