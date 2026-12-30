use std::fs;

use serde_json::Value;

use crate::core::run::prepare_paths::LaunchPaths;

pub struct VersionData {
    pub version_json: Value,
    pub modloader_json: Option<Value>,
    pub main_class: String,
    pub asset_index_name: String,
    pub loader_libs_path: std::path::PathBuf,
}

pub fn load_version_data(
    version_id: &str,
    fabric_version: Option<&str>,
    neoforge_version: Option<&str>,
    paths: &LaunchPaths,
    logs: bool,
) -> Result<VersionData, String> {
    if neoforge_version.is_some_and(|name| !crate::core::safe_name(name)) {
        return Err("invalid version identifier".into());
    }
    let loader = match (fabric_version, neoforge_version) {
        (Some(release), _) => Some(("fabric", "Fabric", release)),
        (None, Some(release)) => Some(("neoforge", "NeoForge", release)),
        (None, None) => None,
    };
    load_with(version_id, loader, paths, logs)
}

/// [`load_version_data`] with the Quilt Loader.
pub fn load_quilt_version_data(
    version_id: &str,
    quilt_version: &str,
    paths: &LaunchPaths,
    logs: bool,
) -> Result<VersionData, String> {
    load_with(
        version_id,
        Some(("quilt", "Quilt", quilt_version)),
        paths,
        logs,
    )
}

/// [`load_version_data`] with Forge.
pub fn load_forge_version_data(
    version_id: &str,
    forge_version: &str,
    paths: &LaunchPaths,
    logs: bool,
) -> Result<VersionData, String> {
    load_with(
        version_id,
        Some(("forge", "Forge", forge_version)),
        paths,
        logs,
    )
}

/// `loader` is its directory in `modloaders`, its name for people and its version.
fn load_with(
    version_id: &str,
    loader: Option<(&str, &str, &str)>,
    paths: &LaunchPaths,
    logs: bool,
) -> Result<VersionData, String> {
    for name in [Some(version_id), loader.map(|l| l.2)]
        .into_iter()
        .flatten()
    {
        if !crate::core::safe_name(name) {
            return Err("invalid version identifier".into());
        }
    }
    let json_content = fs::read_to_string(&paths.version_json)
        .map_err(|e| format!("failed to read client json: {}", e))?;

    let mut version_json: Value = serde_json::from_str(&json_content)
        .map_err(|e| format!("failed to parse client json: {}", e))?;

    let mut jar_id = None;
    // A JSON given directly may inherit from the installed version of its own id
    let installed = paths
        .versions
        .join(version_id)
        .join(format!("{version_id}.json"));
    let mut seen = std::collections::HashSet::new();
    if paths.version_json == installed {
        seen.insert(version_id.to_owned());
    }
    while let Some(parent) = version_json["inheritsFrom"].as_str().map(str::to_owned) {
        if !crate::core::safe_name(&parent) || !seen.insert(parent.clone()) || seen.len() > 32 {
            return Err("invalid version inheritance".into());
        }
        if jar_id.is_none()
            && paths
                .versions
                .join(&parent)
                .join(format!("{parent}.jar"))
                .is_file()
        {
            jar_id = Some(parent.clone())
        }
        let mut base = read_json(&paths.versions.join(&parent).join(format!("{parent}.json")))?;
        version_json
            .as_object_mut()
            .ok_or("expected version object")?
            .remove("inheritsFrom");
        merge(&mut base, version_json);
        version_json = base;
    }
    if let Some(id) = jar_id {
        version_json["jar"] = id.into()
    }
    let modloader_json = if let Some((dir, title, release)) = loader {
        let mut profile = paths.versions.join("modloaders").join(dir).join(version_id);
        // NeoForge has a directory for each release
        if dir == "neoforge" {
            profile.push(release);
        }
        profile.push(format!("{release}.json"));

        if !profile.exists() {
            return Err(format!(
                "{title} {release} is not installed for {version_id}: no {}",
                profile.display()
            ));
        }
        musutils::log!(
            logs,
            "{}: loading {title} profile JSON from {:?}",
            musutils::types::Status::Inf.as_colored_str(),
            profile
        );
        Some(read_json(&profile)?)
    } else {
        None
    };

    let main_class = modloader_json
        .as_ref()
        .and_then(|json| json.get("mainClass"))
        .and_then(|value| value.as_str())
        .or_else(|| {
            version_json
                .get("mainClass")
                .and_then(|value| value.as_str())
        })
        .ok_or_else(|| "missing mainClass inside json".to_string())?
        .to_string();

    let asset_index_name = version_json
        .get("assetIndex")
        .and_then(|asset_index| asset_index.get("id"))
        .and_then(|id| id.as_str())
        .unwrap_or("legacy")
        .to_string();

    let loader_libs_path = match loader {
        Some((dir, ..)) => paths.libs.join("modloaders").join(dir),
        None => paths.libs.clone(),
    };

    Ok(VersionData {
        version_json,
        modloader_json,
        main_class,
        asset_index_name,
        loader_libs_path,
    })
}

fn read_json(path: &std::path::Path) -> Result<Value, String> {
    let data = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&data).map_err(|e| format!("{}: {e}", path.display()))
}
fn merge(base: &mut Value, child: Value) {
    match (base, child) {
        (Value::Object(b), Value::Object(c)) => {
            for (k, v) in c {
                if k == "libraries"
                    && let Some(libs) = b.get_mut(&k).and_then(Value::as_array_mut)
                    && let Some(child_libs) = v.as_array()
                {
                    libs.splice(0..0, child_libs.clone());
                    continue;
                }
                merge(b.entry(k).or_insert(Value::Null), v)
            }
        }
        (Value::Array(b), Value::Array(c)) => b.extend(c),
        (b, c) => *b = c,
    }
}
