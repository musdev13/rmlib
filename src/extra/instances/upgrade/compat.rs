//! Whether the mods accept the versions of each other after an upgrade.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::Path;

#[cfg(feature = "curseforge")]
use super::apply::Staged;
#[cfg(feature = "curseforge")]
use super::dto::{ModSource, UpgradeKind};
use super::dto::{Problem, UpgradePlan};
use super::error::UpgradeError;
use crate::extra::instances::store::one_loader;
use crate::extra::instances::{Instance, Loader};
#[cfg(feature = "curseforge")]
use crate::extra::resman::mods::compat::repeated;
use crate::extra::resman::mods::compat::{ModFile, conflicts};

/// The versions of the game and the loader, as far as they are numbers.
fn platform<'a>(loader: Loader, game: &'a str, release: &'a str) -> Vec<(&'a str, &'a str)> {
    let id = match loader {
        Loader::Fabric => "fabricloader",
        Loader::Quilt => "quilt_loader",
        Loader::NeoForge => "neoforge",
        Loader::Forge => "forge",
    };
    let mut platform = Vec::new();
    // The loaders have other names for snapshots
    if game.starts_with(|c: char| c.is_ascii_digit())
        && game.bytes().all(|c| c.is_ascii_digit() || c == b'.')
    {
        platform.push(("minecraft", game));
    }
    // `latest` names no release yet
    if release.starts_with(|c: char| c.is_ascii_digit()) {
        platform.push((id, release));
    }
    // NeoForge itself accepts mods for the version before
    match (loader, game) {
        (Loader::NeoForge, "1.21.1") => {
            platform.extend([("minecraft", "1.21"), ("neoforge", "21.0.166")])
        }
        (Loader::NeoForge, "1.21.8") => {
            platform.extend([("minecraft", "1.21.7"), ("neoforge", "21.7.26-beta")])
        }
        _ => {}
    }
    platform
}

/// The enabled mods as they will be; `new` is that of [`problems`].
fn after<'a>(
    dir: &Path,
    new: impl Iterator<Item = (Option<&'a str>, &'a str, &'a Path)>,
) -> Result<Vec<ModFile>, UpgradeError> {
    let enabled = |name: &str| name.ends_with(".jar");
    let mut replaced = HashSet::new();
    let mut files = Vec::new();
    for (old, name, path) in new {
        replaced.extend(old);
        if enabled(name) {
            files.push(ModFile {
                path: path.to_path_buf(),
                name: name.to_string(),
                changed: true,
            });
        }
    }
    let installed = match dir.read_dir() {
        Ok(entries) => Some(entries),
        // The loader makes it at the first launch
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(UpgradeError::io(dir)(e)),
    };
    for entry in installed.into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if enabled(&name) && !replaced.contains(name.as_str()) {
            files.push(ModFile {
                path: entry.path(),
                name,
                changed: false,
            });
        }
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

/// `new`: what each downloaded file replaces, its name in `mods` and where it is now.
pub(super) fn problems<'a>(
    instance: &Instance,
    dir: &Path,
    plan: &UpgradePlan,
    new: impl Iterator<Item = (Option<&'a str>, &'a str, &'a Path)>,
) -> Result<Vec<Problem>, UpgradeError> {
    let Some((loader, release)) = one_loader(&instance.config)? else {
        return Ok(Vec::new());
    };
    let files = after(dir, new)?;
    let platform = platform(loader, &plan.game_version, &release);
    let found = conflicts(&files, loader, &platform).into_iter();
    Ok(found
        .map(|conflict| match conflict.breaks {
            true => Problem::Incompatible {
                file: conflict.file,
                other: conflict
                    .other
                    .unwrap_or_else(|| format!("{} {}", conflict.id, conflict.version)),
            },
            false => Problem::WrongVersion {
                file: conflict.file,
                dependency: conflict.id,
                wanted: conflict.wanted,
                version: conflict.version,
            },
        })
        .collect())
}

/// Each site knows the mods of the other one only if the files are the same. What a mod
/// needs is left out if it is there already; what was asked for is a problem then.
#[cfg(feature = "curseforge")]
pub(super) fn without_repeated(
    instance: &Instance,
    dir: &Path,
    plan: &UpgradePlan,
    mut files: Vec<Staged>,
    ignore_problems: bool,
) -> Result<Vec<Staged>, UpgradeError> {
    // Without CurseForge nothing is compared
    let added = |name: &str| {
        let mut added = plan.added.iter().filter(|_| plan.asked_curseforge);
        added.find(|a| a.file == name)
    };
    let Some((loader, _)) = one_loader(&instance.config)? else {
        return Ok(files);
    };
    if plan.kind != UpgradeKind::Mods || !files.iter().any(|f| added(&f.name).is_some()) {
        return Ok(files);
    }
    let new = files
        .iter()
        .map(|f| (f.old.as_deref(), f.name.as_str(), &*f.staged));
    let mut all = after(dir, new)?;
    for file in &mut all {
        file.changed &= added(&file.name).is_some();
    }
    // Of two new ones the first stays
    all.sort_by_key(|file| {
        added(&file.name).map(|a| (a.source == ModSource::CurseForge, !a.needed_by.is_empty()))
    });
    let mut problems = Vec::new();
    for (file, other) in repeated(&all, loader) {
        let needed = added(&file).is_some_and(|added| !added.needed_by.is_empty());
        if needed {
            files.retain(|staged| staged.name != file);
        } else if !ignore_problems {
            problems.push(Problem::SameMod { file, other });
        }
    }
    match problems.is_empty() {
        true => Ok(files),
        false => Err(UpgradeError::Blocked(problems)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_and_the_loader_have_a_version() {
        let names = |loader, game, release| {
            let platform = platform(loader, game, release);
            let names = platform
                .iter()
                .map(|(id, version)| format!("{id} {version}"));
            names.collect::<Vec<_>>().join(", ")
        };
        assert_eq!(
            names(Loader::Fabric, "1.21.1", "0.16.9"),
            "minecraft 1.21.1, fabricloader 0.16.9"
        );
        assert_eq!(names(Loader::Quilt, "26w14a", "latest"), "");
        assert_eq!(
            names(Loader::NeoForge, "1.21.1", "21.1.200"),
            "minecraft 1.21.1, neoforge 21.1.200, minecraft 1.21, neoforge 21.0.166"
        );
    }
}
