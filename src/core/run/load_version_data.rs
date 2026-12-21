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
    for name in [Some(version_id), fabric_version, neoforge_version]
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
    let mut seen = std::collections::HashSet::from([version_id.to_owned()]);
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
    let modloader_json = if let Some(fab_ver) = fabric_version {
        let fabric_json_path = paths
            .versions
            .join("modloaders")
            .join("fabric")
            .join(version_id)
            .join(format!("{}.json", fab_ver));

        if fabric_json_path.exists() {
            musutils::log!(
                logs,
                "{}: loading Fabric profile JSON from {:?}",
                musutils::types::Status::Inf.as_colored_str(),
                fabric_json_path
            );

            Some(read_json(&fabric_json_path)?)
        } else {
            musutils::log!(
                logs,
                "{}: Fabric version `{}` requested, but profile JSON was not found at {:?}",
                musutils::types::Status::Warn.as_colored_str(),
                fab_ver,
                fabric_json_path
            );

            None
        }
    } else if let Some(neoforge_ver) = neoforge_version {
        let neoforge_json_path = paths
            .versions
            .join("modloaders")
            .join("neoforge")
            .join(version_id)
            .join(neoforge_ver)
            .join(format!("{}.json", neoforge_ver));

        if neoforge_json_path.exists() {
            musutils::log!(
                logs,
                "{}: loading NeoForge profile JSON from {:?}",
                musutils::types::Status::Inf.as_colored_str(),
                neoforge_json_path
            );

            Some(read_json(&neoforge_json_path)?)
        } else {
            musutils::log!(
                logs,
                "{}: NeoForge version `{}` requested, but profile JSON was not found at {:?}",
                musutils::types::Status::Warn.as_colored_str(),
                neoforge_ver,
                neoforge_json_path
            );

            None
        }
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

    let loader_libs_path = if fabric_version.is_some() {
        paths.libs.join("modloaders").join("fabric")
    } else if neoforge_version.is_some() {
        paths.libs.join("modloaders").join("neoforge")
    } else {
        paths.libs.clone()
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
