use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::core::run::{LaunchOptions, load_version_data, prepare_paths};
use crate::core::{safe_name, safe_relative};

#[derive(Debug, PartialEq)]
pub(crate) enum LegacyAssets {
    /// 1.6-1.7.2: `<assets>/virtual/legacy`
    Virtual,
    /// Before 1.6: `<game>/resources`
    Resources,
}

impl LegacyAssets {
    pub(crate) fn of(version_json: &Value) -> Option<Self> {
        let id = version_json["assets"]
            .as_str()
            .or_else(|| version_json["assetIndex"]["id"].as_str())
            .unwrap_or("legacy");
        match id {
            "legacy" => Some(Self::Virtual),
            "pre-1.6" => Some(Self::Resources),
            _ => None,
        }
    }
}

pub(super) async fn prepare_resources(opts: &LaunchOptions) -> Result<(), String> {
    let paths = prepare_paths(
        &opts.version_id,
        &opts.versions_path,
        &opts.assets_path,
        &opts.libs_path,
        &opts.native_path,
        &opts.game_path,
    )?;
    let version = load_version_data(&opts.version_id, None, None, &paths, true)?;
    if LegacyAssets::of(&version.version_json) != Some(LegacyAssets::Resources) {
        return Ok(());
    }
    tokio::task::spawn_blocking(move || {
        copy_resources(&paths.assets, &version.asset_index_name, &paths.game)
    })
    .await
    .map_err(|e| format!("could not copy sounds: {e}"))?
}

// Existing files stay: players replace sounds here
fn copy_resources(assets: &Path, index_name: &str, game: &Path) -> Result<(), String> {
    if !safe_name(index_name) {
        return Err("invalid asset index id".into());
    }
    let index_path = assets.join("indexes").join(format!("{index_name}.json"));
    let index: Value = fs::read(index_path)
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default();
    let Some(objects) = index["objects"].as_object() else {
        return Ok(());
    };
    let resources = game.join("resources");
    for (name, object) in objects {
        let hash = object["hash"].as_str().unwrap_or_default();
        let Some(subdir) = hash.get(..2) else {
            continue;
        };
        if !safe_name(hash) || !safe_relative(name) {
            continue;
        }
        let source = assets.join("objects").join(subdir).join(hash);
        let target = resources.join(name);
        if target.exists() || !source.is_file() {
            continue;
        }
        fs::read(&source)
            .and_then(|data| musutils::fs::write_atomic(&target, data))
            .map_err(|e| format!("could not copy sounds to {}: {e}", target.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn legacy_assets_of_a_version() {
        for (version, expected) in [
            (json!({"assets": "legacy"}), Some(LegacyAssets::Virtual)),
            (json!({"assets": "pre-1.6"}), Some(LegacyAssets::Resources)),
            (
                json!({"assetIndex": {"id": "pre-1.6"}}),
                Some(LegacyAssets::Resources),
            ),
            (json!({}), Some(LegacyAssets::Virtual)),
            (json!({"assets": "1.7.4"}), None),
            (json!({"assetIndex": {"id": "19"}}), None),
        ] {
            assert_eq!(LegacyAssets::of(&version), expected, "{version}");
        }
    }

    #[test]
    fn copy_resources_keeps_replaced_files_and_skips_missing_ones() {
        let temp = tempfile::tempdir().unwrap();
        let (assets, game) = (temp.path().join("assets"), temp.path().join("game"));
        let index = json!({"objects": {
            "newsound/step/grass1.ogg": {"hash": "aa11"},
            "music/calm1.ogg": {"hash": "aa11"},
            "music/calm2.ogg": {"hash": "bb22"},
            "../outside.ogg": {"hash": "aa11"},
            "broken.ogg": {"hash": "€"},
        }});
        fs::create_dir_all(assets.join("indexes")).unwrap();
        fs::write(assets.join("indexes/pre-1.6.json"), index.to_string()).unwrap();
        fs::create_dir_all(assets.join("objects/aa")).unwrap();
        fs::write(assets.join("objects/aa/aa11"), b"sound").unwrap();
        fs::create_dir_all(game.join("resources/music")).unwrap();
        fs::write(game.join("resources/music/calm1.ogg"), b"mine").unwrap();

        copy_resources(&assets, "pre-1.6", &game).unwrap();

        let read = |name: &str| fs::read(game.join("resources").join(name)).ok();
        assert_eq!(read("newsound/step/grass1.ogg").unwrap(), b"sound");
        assert_eq!(read("music/calm1.ogg").unwrap(), b"mine");
        assert_eq!(read("music/calm2.ogg"), None);
        assert!(!game.join("outside.ogg").exists());
        let step = fs::read_dir(game.join("resources/newsound/step")).unwrap();
        assert_eq!(step.count(), 1, "a temporary file is left");
    }

    #[test]
    fn copy_resources_without_installed_assets_does_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        copy_resources(&temp.path().join("assets"), "pre-1.6", &game).unwrap();
        assert!(!game.exists());
    }
}
