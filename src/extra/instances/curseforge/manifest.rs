use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use serde::Deserialize;

use crate::extra::instances::pack::{Awaited, FileId};
use crate::extra::modrinth::{ModrinthError, MrpackInfo, Pack, open_pack, safe_path};

const MANIFEST: &str = "manifest.json";
const MODPACK: &str = "minecraftModpack";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    minecraft: Minecraft,
    manifest_type: Option<String>,
    name: Option<String>,
    version: Option<String>,
    #[serde(default)]
    files: Vec<ManifestFile>,
    overrides: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Minecraft {
    version: String,
    #[serde(default)]
    mod_loaders: Vec<ModLoader>,
}

#[derive(Debug, Deserialize)]
struct ModLoader {
    id: String,
    #[serde(default)]
    primary: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct ManifestFile {
    #[serde(rename = "projectID")]
    project: u32,
    #[serde(rename = "fileID")]
    file: u32,
    #[serde(default = "yes")]
    required: bool,
}

/// `fabric-0.16.0` as `fabric-loader` and `0.16.0`, the way an `.mrpack` names it.
fn loader(id: &str, minecraft: &str) -> (String, String) {
    let (name, version) = id.split_once('-').unwrap_or((id, ""));
    let name = match name {
        "fabric" => "fabric-loader",
        "quilt" => "quilt-loader",
        other => other,
    };
    // NeoForge for 1.20.1 has the game before its version
    let before = format!("{minecraft}-");
    let version = version.strip_prefix(&before).unwrap_or(version);
    (name.to_string(), version.to_string())
}

impl Manifest {
    fn info(&self) -> MrpackInfo {
        let minecraft = &self.minecraft;
        let mut dependencies = BTreeMap::new();
        let loaders = &minecraft.mod_loaders;
        let primary = loaders.iter().find(|loader| loader.primary);
        if let Some(chosen) = primary.or(loaders.first()) {
            dependencies.extend([loader(&chosen.id, &minecraft.version)]);
        }
        dependencies.insert("minecraft".to_string(), minecraft.version.clone());
        MrpackInfo {
            name: self.name.clone().unwrap_or_default(),
            version_id: self.version.clone().unwrap_or_default(),
            dependencies,
        }
    }
}

/// Whether the archive is a modpack of CurseForge rather than an `.mrpack`.
pub fn is_curseforge_pack(archive: &Path) -> bool {
    let zip = std::fs::File::open(archive).map(zip::ZipArchive::new);
    let Ok(Ok(zip)) = zip else {
        return false;
    };
    let has = |name| zip.index_for_name(name).is_some();
    has(MANIFEST) && !has("modrinth.index.json")
}

/// The pack without its files, and the files it names. Downloads and writes nothing.
pub(in crate::extra::instances) fn open(
    archive: &Path,
) -> Result<(Pack, Vec<Awaited>), ModrinthError> {
    let (zip, manifest) = open_pack::<Manifest>(archive, MANIFEST)?;
    let kind = manifest.manifest_type.as_deref().unwrap_or(MODPACK);
    if kind != MODPACK {
        return Err(ModrinthError::InvalidArgument(format!(
            "the manifest is not of a Minecraft modpack: {kind:?}"
        )));
    }
    let info = manifest.info();
    let overrides = safe_path(manifest.overrides.as_deref().unwrap_or("overrides"))?;
    let pack = Pack::with_overrides(zip, info, Vec::new(), &[&overrides], &[])?;
    let mut seen = HashSet::new();
    let files = manifest.files.into_iter().map(|one| Awaited {
        id: FileId {
            project: one.project,
            file: one.file,
        },
        required: one.required,
        instead: None,
    });
    Ok((pack, files.filter(|one| seen.insert(one.id)).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loaders_have_the_names_of_an_mrpack() {
        for (id, minecraft, name, version) in [
            ("fabric-0.16.0", "1.21.1", "fabric-loader", "0.16.0"),
            ("quilt-0.27.0", "1.21.1", "quilt-loader", "0.27.0"),
            ("neoforge-21.1.77", "1.21.1", "neoforge", "21.1.77"),
            ("neoforge-1.20.1-47.1.3", "1.20.1", "neoforge", "47.1.3"),
            ("forge-47.2.0", "1.20.1", "forge", "47.2.0"),
            ("rift", "1.13", "rift", ""),
        ] {
            assert_eq!(loader(id, minecraft), (name.into(), version.into()), "{id}");
        }
    }

    #[test]
    fn the_primary_loader_counts() {
        let info = |loaders: &str| {
            let text = format!(
                r#"{{"minecraft": {{"version": "1.20.1", "modLoaders": {loaders}}}, "version": null}}"#
            );
            let manifest: Manifest = serde_json::from_str(&text).unwrap();
            manifest.info().dependencies
        };
        assert_eq!(info("[]").len(), 1);
        let both = info(r#"[{"id": "forge-47.2.0"}, {"id": "fabric-0.16.0", "primary": true}]"#);
        assert_eq!(both["fabric-loader"], "0.16.0");
        assert_eq!(both.len(), 2);
        assert_eq!(info(r#"[{"id": "forge-47.2.0"}]"#)["forge"], "47.2.0");
    }
}
