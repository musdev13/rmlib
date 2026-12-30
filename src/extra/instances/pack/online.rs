//! Modpacks on Modrinth: a version by the name of its pack, and updates of instances.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::error::PackError;
use super::plan::LOOKUP_BATCH;
use super::record::Record;
use crate::core::disk::check_space;
use crate::extra::instances::{InstanceError, Instances};
use crate::extra::modrinth::client::get_json;
use crate::extra::modrinth::project::get_project;
use crate::extra::modrinth::version::{get_project_versions, versions_from_hashes};
use crate::extra::modrinth::{
    ModrinthError, Project, Version, VersionFilters, VersionType, download_to_sha512,
    latest_versions_from_hashes,
};

/// The loader Modrinth has for modpacks when it is asked by a hash.
const PACK_LOADER: &str = "mrpack";

/// What there is for the modpack of an instance, see [`Instances::pack_updates`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct PackUpdates {
    pub current: Version,
    /// The version of the instance.
    pub minecraft: String,
    /// The newest one for `minecraft`, if it is newer than `current`.
    pub update: Option<Version>,
    /// The newest one of all if it is for a later Minecraft version. Worlds played in
    /// it cannot go back.
    pub later_minecraft: Option<Version>,
}

struct Installed {
    name: String,
    sha1: String,
    minecraft: String,
}

fn channels(least: VersionType) -> &'static [VersionType] {
    use VersionType::{Alpha, Beta, Release};
    match least {
        Release => &[Release],
        Beta => &[Release, Beta],
        Alpha => &[Release, Beta, Alpha],
    }
}

/// `None` for snapshots: their order is not in their names.
fn numbers(minecraft: &str) -> Option<Vec<u32>> {
    minecraft.split('.').map(|part| part.parse().ok()).collect()
}

pub(in crate::extra::instances) fn is_later<S: AsRef<str>>(theirs: &[S], minecraft: &str) -> bool {
    let Some(ours) = numbers(minecraft) else {
        return false;
    };
    let theirs: Option<Vec<_>> = theirs.iter().map(|v| numbers(v.as_ref())).collect();
    theirs.is_some_and(|theirs| !theirs.is_empty() && theirs.iter().all(|v| *v > ours))
}

fn allowed(version: &Version, channels: &[VersionType]) -> bool {
    channels.iter().any(|c| c.as_str() == version.version_type)
}

fn newest(versions: Vec<Version>) -> Option<Version> {
    // The dates are in the order of their text
    versions
        .into_iter()
        .max_by(|a, b| a.date_published.cmp(&b.date_published))
}

/// The whole list of a pack can take megabytes, so only a part of it is asked for.
async fn list(
    project_id: &str,
    query: &[(&str, String)],
    channels: &[VersionType],
) -> Result<Vec<Version>, ModrinthError> {
    let mut versions: Vec<Version> =
        get_json(&format!("/project/{project_id}/version"), query).await?;
    versions.retain(|version| allowed(version, channels));
    Ok(versions)
}

/// Finds a version of a modpack by its slug or id: `wanted` by the number or id, else
/// the newest one that is at least as stable as `channel`.
pub async fn find_pack_version(
    project: &str,
    wanted: Option<&str>,
    channel: VersionType,
) -> Result<Version, PackError> {
    // Before anything is asked: it becomes a part of the address
    let valid = |c: char| c.is_ascii_alphanumeric() || "!@$()`.+,\"-_'".contains(c);
    if project.trim_matches('.').is_empty() || !project.chars().all(valid) {
        return Err(PackError::NoSuchPack(project.to_string()));
    }
    let found = get_project(project).await.map_err(|e| match e {
        ModrinthError::NotFound(_) => PackError::NoSuchPack(project.to_string()),
        e => e.into(),
    })?;
    if found.project_type != "modpack" {
        return Err(PackError::NotAModpack {
            title: found.title,
            kind: found.project_type,
        });
    }
    let Some(wanted) = wanted else {
        let mut versions = Vec::new();
        for channel in channels(channel) {
            let query = [
                ("version_type", channel.as_str().to_string()),
                ("limit", "1".to_string()),
            ];
            versions.extend(list(&found.id, &query, &[*channel]).await?);
        }
        return newest(versions).ok_or(PackError::NoSuchVersion {
            title: found.title,
            wanted: None,
        });
    };
    let mut versions = get_project_versions(&found.id, &VersionFilters::default()).await?;
    if let Some(at) = versions.iter().position(|version| version.id == wanted) {
        return Ok(versions.swap_remove(at));
    }
    versions.retain(|version| version.version_number == wanted);
    // Those for several loaders or games can share a number
    let differ =
        |a: &Version, b: &Version| a.loaders != b.loaders || a.game_versions != b.game_versions;
    if versions.windows(2).any(|pair| differ(&pair[0], &pair[1])) {
        return Err(PackError::SeveralVersions {
            title: found.title,
            versions,
        });
    }
    newest(versions).ok_or(PackError::NoSuchVersion {
        title: found.title,
        wanted: Some(wanted.to_string()),
    })
}

/// Downloads and checks the `.mrpack` of a version as `dir/pack.mrpack`. Keep it until
/// [`Instances::apply_pack`] is done.
pub async fn download_pack_version(version: &Version, dir: &Path) -> Result<PathBuf, PackError> {
    // Else only found out after the download
    if cfg!(not(feature = "forge"))
        && !version.loaders.is_empty()
        && version.loaders.iter().all(|loader| loader == "forge")
    {
        return Err(InstanceError::UnsupportedLoader("forge".into()).into());
    }
    // Others can lie beside it, such as signatures
    let file = version
        .primary_file()
        .filter(|file| file.filename.ends_with(".mrpack"));
    let Some((file, sha512)) = file.and_then(|f| Some((f, f.hashes.sha512.as_deref()?))) else {
        return Err(PackError::NoPackFile(version.version_number.clone()));
    };
    check_space(dir, file.size).map_err(PackError::io(dir))?;
    let path = dir.join("pack.mrpack");
    download_to_sha512(&file.url, &path, sha512).await?;
    Ok(path)
}

/// `found`, or if that is for another loader than `current`, the newest one that is
/// not: asked by a hash, Modrinth does not look at the loaders of modpacks.
async fn for_the_same_loader(
    found: Option<&Version>,
    current: &Version,
    minecraft: Option<&str>,
    channels: &[VersionType],
) -> Result<Option<Version>, ModrinthError> {
    let same = |version: &Version| current.loaders.iter().any(|l| version.supports_loader(l));
    let Some(found) = found else {
        return Ok(None);
    };
    if same(found) {
        return Ok(Some(found.clone()));
    }
    let query = match minecraft {
        Some(minecraft) => ("game_versions", serde_json::json!([minecraft]).to_string()),
        None => ("limit", "50".to_string()),
    };
    let mut versions = list(&current.project_id, &[query], channels).await?;
    versions.retain(|v| same(v) && minecraft.is_none_or(|m| v.supports_game_version(m)));
    Ok(newest(versions))
}

async fn look_up(
    installed: &[Installed],
    channel: VersionType,
) -> Result<BTreeMap<String, PackUpdates>, ModrinthError> {
    let hashes: HashSet<&str> = installed.iter().map(|i| i.sha1.as_str()).collect();
    let hashes: Vec<&str> = hashes.into_iter().collect();
    let channels = channels(channel);
    let (mut current, mut newest) = (HashMap::new(), HashMap::new());
    for batch in hashes.chunks(LOOKUP_BATCH) {
        current.extend(versions_from_hashes(batch).await?);
    }
    let known: Vec<&str> = current.keys().map(String::as_str).collect();
    for batch in known.chunks(LOOKUP_BATCH) {
        newest.extend(latest_versions_from_hashes(batch, &[PACK_LOADER], &[], channels).await?);
    }
    let mut by_minecraft: BTreeMap<&str, HashSet<&str>> = BTreeMap::new();
    for one in installed.iter().filter(|i| current.contains_key(&i.sha1)) {
        let hashes = by_minecraft.entry(&one.minecraft).or_default();
        hashes.insert(&one.sha1);
    }
    let mut same = HashMap::new();
    for (minecraft, hashes) in by_minecraft {
        let hashes: Vec<&str> = hashes.into_iter().collect();
        for batch in hashes.chunks(LOOKUP_BATCH) {
            let found =
                latest_versions_from_hashes(batch, &[PACK_LOADER], &[minecraft], channels).await?;
            same.extend(found.into_iter().map(|(sha1, v)| ((sha1, minecraft), v)));
        }
    }

    let mut out = BTreeMap::new();
    for one in installed {
        let Some(current) = current.get(&one.sha1) else {
            continue;
        };
        let minecraft = one.minecraft.as_str();
        // The newest of a more stable channel can be the older one
        let newer = |version: &&Version| version.date_published > current.date_published;
        let update = same.get(&(one.sha1.clone(), minecraft)).filter(newer);
        let update = for_the_same_loader(update, current, Some(minecraft), channels).await?;
        let later = newest.get(&one.sha1);
        let later = for_the_same_loader(later, current, None, channels).await?;
        let updates = PackUpdates {
            current: current.clone(),
            minecraft: minecraft.to_string(),
            update: update.filter(|version| newer(&version)),
            later_minecraft: later.filter(|version| is_later(&version.game_versions, minecraft)),
        };
        out.insert(one.name.clone(), updates);
    }
    Ok(out)
}

impl Instances {
    fn installed_pack(&self, name: &str) -> Result<Installed, PackError> {
        let instance = self.get(name)?;
        let (record, _) = Record::read(name, &instance.dir)?;
        let is_hash = record.sha1.len() == 40 && record.sha1.bytes().all(|b| b.is_ascii_hexdigit());
        if !is_hash || record.fingerprint.is_some() {
            return Err(PackError::NotOnModrinth(name.to_string()));
        }
        Ok(Installed {
            name: name.to_string(),
            sha1: record.sha1.to_lowercase(),
            minecraft: instance.config.version_id.unwrap_or_default(),
        })
    }

    /// Asks Modrinth about many instances at once, by the hash of their `.mrpack`.
    /// Those without a list of files and packs that Modrinth does not know are left out.
    pub async fn pack_updates(
        &self,
        names: &[String],
        channel: VersionType,
    ) -> Result<BTreeMap<String, PackUpdates>, PackError> {
        let installed: Vec<Installed> = names
            .iter()
            .filter_map(|name| self.installed_pack(name).ok())
            .collect();
        if installed.is_empty() {
            return Ok(BTreeMap::new());
        }
        Ok(look_up(&installed, channel).await?)
    }

    /// The same for one instance, with the reason if there is no answer.
    pub async fn pack_update(
        &self,
        name: &str,
        channel: VersionType,
    ) -> Result<PackUpdates, PackError> {
        let installed = self.installed_pack(name)?;
        let mut found = look_up(&[installed], channel).await?;
        found
            .remove(name)
            .ok_or_else(|| PackError::NotOnModrinth(name.to_string()))
    }

    /// The project of its modpack on Modrinth, found by the hash of the `.mrpack`.
    pub async fn pack_project(&self, name: &str) -> Result<Project, PackError> {
        let sha1 = self.installed_pack(name)?.sha1;
        let version = versions_from_hashes(&[sha1.as_str()]).await?.remove(&sha1);
        let version = version.ok_or_else(|| PackError::NotOnModrinth(name.to_string()))?;
        Ok(get_project(&version.project_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_minecraft_versions() {
        for (theirs, ours, later) in [
            (&["26.3"][..], "26.2", true),
            (&["1.21.10"], "1.21.9", true),
            (&["1.21.1"], "1.21", true),
            (&["26.2", "26.3"], "26.2", false),
            (&["1.21.1"], "26.2", false),
            (&["26w14a"], "26.2", false),
            (&["26.3"], "26w14a", false),
            (&[], "26.2", false),
        ] {
            assert_eq!(is_later(theirs, ours), later, "{theirs:?} {ours}");
        }
    }
}
