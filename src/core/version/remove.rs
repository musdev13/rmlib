//! Removing an installed version.

use std::path::{Component, Path};

use super::ErrorType;
use super::error::with_path;

/// Removes the version `id` from `versions` together with the loader profiles
/// installed for it. Libraries and assets are shared and stay. A link is never
/// followed, and a directory without `<id>.json` is not a version.
///
/// Instances may still use it: ask `Instances::version_users`.
pub fn remove_version(versions: &Path, id: &str) -> Result<(), ErrorType> {
    let mut parts = Path::new(id).components();
    if !matches!((parts.next(), parts.next()), (Some(Component::Normal(p)), None) if p == id)
        || !crate::core::safe_name(id)
        || id == "modloaders"
    {
        return Err(ErrorType::InvalidData(format!(
            "{id:?} is not the name of a version"
        )));
    }
    let dir = versions.join(id);
    let real = |dir: &Path| dir.symlink_metadata().is_ok_and(|m| m.is_dir());
    if !real(&dir) || !dir.join(format!("{id}.json")).is_file() {
        return Err(ErrorType::NotFound(id.to_string()));
    }
    std::fs::remove_dir_all(&dir).map_err(with_path(&dir))?;
    for loader in ["fabric", "quilt", "neoforge", "forge"] {
        let dir = versions.join("modloaders").join(loader).join(id);
        if real(&dir) {
            std::fs::remove_dir_all(&dir).map_err(with_path(&dir))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remove_version_takes_its_loaders_and_refuses() {
        let tmp = tempfile::tempdir().unwrap();
        let versions = tmp.path().join("versions");
        let write = |path: &str| {
            let path = tmp.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "{}").unwrap();
        };
        write("versions/1.0/1.0.json");
        write("versions/2.0/2.0.json");
        write("versions/modloaders/fabric/1.0/0.1.json");
        write("versions/modloaders/fabric/2.0/0.1.json");
        write("versions/empty/other.json");
        write("outside/link/link.json");
        for id in ["", "..", ".", "1.0/", "a/b", "modloaders"] {
            assert!(
                matches!(
                    remove_version(&versions, id),
                    Err(ErrorType::InvalidData(_))
                ),
                "{id:?}"
            );
        }
        let missing = |id| matches!(remove_version(&versions, id), Err(ErrorType::NotFound(_)));
        assert!(missing("empty") && missing("3.0"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tmp.path().join("outside/link"), versions.join("link"))
                .unwrap();
            assert!(missing("link"));
        }
        remove_version(&versions, "1.0").unwrap();
        assert!(!versions.join("1.0").exists());
        assert!(!versions.join("modloaders/fabric/1.0").exists());
        assert!(versions.join("2.0/2.0.json").is_file());
        assert!(versions.join("modloaders/fabric/2.0/0.1.json").is_file());
        assert!(tmp.path().join("outside/link/link.json").is_file());
    }
}
