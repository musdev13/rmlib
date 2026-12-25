use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};

use super::{InstallEvent, InstallOptions, install_with};
use crate::core::log4j::log_config;
use crate::core::run::dto::LaunchContext;
use crate::core::run::legacy_assets::LegacyAssets;
use crate::core::run::{resolve_environment, verify_libraries::artifacts};
use crate::core::version::ErrorType;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstallVerification {
    pub version_id: String,
    pub missing: Vec<String>,
    pub corrupt: Vec<String>,
    pub repaired: bool,
}

pub(crate) fn sha1_file(path: &Path) -> Result<String, ErrorType> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(crate::core::version::with_path(path))?;
    let mut hasher = Sha1::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(crate::core::version::with_path(path))?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn check_file(path: &Path, expected: Option<&str>, report: &mut InstallVerification) -> bool {
    if !path.is_file() {
        report.missing.push(path.display().to_string());
        return false;
    }
    if let Some(expected) = expected
        && !sha1_file(path).is_ok_and(|actual| actual.eq_ignore_ascii_case(expected))
    {
        report.corrupt.push(path.display().to_string());
        return false;
    }
    true
}

fn diagnose(
    json: &serde_json::Value,
    version_id: &str,
    versions: &Path,
    libs: &Path,
    assets: &Path,
) -> Result<InstallVerification, ErrorType> {
    let mut report = InstallVerification {
        version_id: version_id.to_string(),
        ..Default::default()
    };
    let client = json.get("downloads").and_then(|d| d.get("client"));
    let client_path = versions.join(version_id).join(format!("{version_id}.jar"));
    check_file(
        &client_path,
        client.and_then(|c| c.get("sha1")).and_then(|x| x.as_str()),
        &mut report,
    );

    let env = resolve_environment();
    let ctx = LaunchContext {
        my_os: env.my_os,
        my_arch: env.my_arch,
        placeholders: Default::default(),
    };
    for item in artifacts(json, &ctx).map_err(ErrorType::Io)? {
        check_file(&libs.join(item.path), item.sha1.as_deref(), &mut report);
    }

    if let Some(config) = log_config(json, None) {
        check_file(&config.path(assets), Some(config.sha1), &mut report);
    }

    let asset_index = &json["assetIndex"];
    let index_id = asset_index
        .get("id")
        .and_then(|x| x.as_str())
        .unwrap_or("legacy");
    if !crate::core::safe_name(index_id) {
        return Err(ErrorType::InvalidData("invalid asset index id".into()));
    }
    let index_path = assets.join("indexes").join(format!("{index_id}.json"));
    let index_ok = check_file(
        &index_path,
        asset_index.get("sha1").and_then(|x| x.as_str()),
        &mut report,
    );
    if index_ok {
        let index: serde_json::Value = serde_json::from_slice(
            &std::fs::read(&index_path).map_err(crate::core::version::with_path(&index_path))?,
        )?;
        let objects = index["objects"]
            .as_object()
            .ok_or_else(|| ErrorType::InvalidData("asset index has no objects map".into()))?;
        let named_copies = LegacyAssets::of(json) == Some(LegacyAssets::Virtual);
        let named_dir = assets.join("virtual").join("legacy");
        for (name, object) in objects {
            let hash = object
                .get("hash")
                .and_then(|x| x.as_str())
                .ok_or_else(|| ErrorType::InvalidData(format!("asset {name} has no hash")))?;
            if hash.len() != 40 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(ErrorType::InvalidData(format!(
                    "asset {name} has invalid SHA-1"
                )));
            }
            check_file(
                &assets.join("objects").join(&hash[..2]).join(hash),
                Some(hash),
                &mut report,
            );
            if named_copies {
                if !crate::core::safe_relative(name) {
                    return Err(ErrorType::InvalidData(format!(
                        "asset {name} has an unsafe name"
                    )));
                }
                check_file(&named_dir.join(name), Some(hash), &mut report);
            }
        }
    }
    report.missing.sort();
    report.corrupt.sort();
    Ok(report)
}

/// Checks the installed client JAR, libraries and assets. With `repair`, only
/// affected download stages run, and the returned report reflects the final state.
pub async fn verify_installation(
    version_id: &str,
    versions: &Path,
    libs: &Path,
    assets: &Path,
    repair: bool,
) -> Result<InstallVerification, ErrorType> {
    verify_installation_with(version_id, versions, libs, assets, repair, |_| {}).await
}

/// Checks an installation and reports repair stage/progress events when repair is enabled.
pub async fn verify_installation_with<F>(
    version_id: &str,
    versions: &Path,
    libs: &Path,
    assets: &Path,
    repair: bool,
    on_event: F,
) -> Result<InstallVerification, ErrorType>
where
    F: Fn(InstallEvent) + Send + Sync,
{
    if !crate::core::safe_name(version_id) {
        return Err(ErrorType::InvalidData("invalid version id".into()));
    }
    let json_path: PathBuf = versions.join(version_id).join(format!("{version_id}.json"));
    let json_bytes = match std::fs::read(&json_path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && repair => {
            // Without the local manifest there is nothing to inspect. Resolve it from
            // the official version manifest, then restore the full installation.
            let options = InstallOptions {
                version_id: Some(version_id.to_owned()),
                json_path: None,
                versions_path: Some(versions.to_path_buf()),
                libs_path: Some(libs.to_path_buf()),
                assets_path: Some(assets.to_path_buf()),
                soft: true,
                iclient: true,
                ilibs: true,
                iassets: true,
                ijava: false,
                runtime_path: None,
                alibs: 16,
                aassets: 32,
            };
            install_with(&options, &on_event).await?;
            std::fs::read(&json_path).map_err(crate::core::version::with_path(&json_path))?
        }
        Err(error) => return Err(crate::core::version::with_path(&json_path)(error)),
    };
    let json: serde_json::Value = serde_json::from_slice(&json_bytes)?;
    let mut report = diagnose(&json, version_id, versions, libs, assets)?;
    if !repair || (report.missing.is_empty() && report.corrupt.is_empty()) {
        return Ok(report);
    }
    let affected = |base: &Path, report: &InstallVerification| {
        report
            .missing
            .iter()
            .chain(&report.corrupt)
            .any(|p| Path::new(p).starts_with(base))
    };
    let options = InstallOptions {
        version_id: None,
        json_path: Some(json_path),
        versions_path: Some(versions.to_path_buf()),
        libs_path: Some(libs.to_path_buf()),
        assets_path: Some(assets.to_path_buf()),
        soft: true,
        iclient: affected(&versions.join(version_id), &report),
        ilibs: affected(libs, &report),
        iassets: affected(assets, &report),
        ijava: false,
        runtime_path: None,
        alibs: 16,
        aassets: 32,
    };
    install_with(&options, &on_event).await?;
    report = diagnose(&json, version_id, versions, libs, assets)?;
    report.repaired = true;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha1(bytes: &[u8]) -> String {
        Sha1::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    #[tokio::test]
    async fn verify_installation_reports_missing_and_corrupt_files() {
        let temp = tempfile::tempdir().unwrap();
        let versions = temp.path().join("versions");
        let libs = temp.path().join("libs");
        let assets = temp.path().join("assets");
        let version_dir = versions.join("test");
        std::fs::create_dir_all(&version_dir).unwrap();
        std::fs::create_dir_all(libs.join("x/y/1")).unwrap();
        std::fs::create_dir_all(assets.join("indexes")).unwrap();
        std::fs::create_dir_all(assets.join("objects").join(&sha1(b"asset")[..2])).unwrap();
        std::fs::write(version_dir.join("test.jar"), b"wrong-client").unwrap();
        std::fs::write(libs.join("x/y/1/y-1.jar"), b"correct-lib").unwrap();
        std::fs::write(
            assets
                .join("objects")
                .join(&sha1(b"asset")[..2])
                .join(sha1(b"asset")),
            b"asset",
        )
        .unwrap();
        let index = serde_json::json!({"objects":{"textures/a.png":{"hash":sha1(b"asset")}}});
        let index_bytes = serde_json::to_vec(&index).unwrap();
        std::fs::write(assets.join("indexes/test-assets.json"), &index_bytes).unwrap();
        let version = serde_json::json!({
            "downloads":{"client":{"sha1":sha1(b"client")}},
            "assetIndex":{"id":"test-assets","sha1":sha1(&index_bytes)},
            "libraries":[{"name":"x:y:1","downloads":{"artifact":{"path":"x/y/1/y-1.jar","sha1":sha1(b"correct-lib")}}}]
        });
        std::fs::write(
            version_dir.join("test.json"),
            serde_json::to_vec(&version).unwrap(),
        )
        .unwrap();

        let report = verify_installation("test", &versions, &libs, &assets, false)
            .await
            .unwrap();
        assert_eq!(report.missing.len(), 0);
        assert_eq!(
            report.corrupt,
            vec![version_dir.join("test.jar").display().to_string()]
        );
    }
    #[tokio::test]
    async fn the_log_configuration_of_an_old_version_is_checked() {
        let temp = tempfile::tempdir().unwrap();
        let [versions, libs, assets] =
            ["versions", "libs", "assets"].map(|name| temp.path().join(name));
        std::fs::create_dir_all(versions.join("1.8.9")).unwrap();
        std::fs::create_dir_all(assets.join("indexes")).unwrap();
        std::fs::create_dir_all(assets.join("log_configs")).unwrap();
        std::fs::write(versions.join("1.8.9/1.8.9.jar"), b"").unwrap();
        std::fs::write(assets.join("indexes/1.8.json"), b"{\"objects\":{}}").unwrap();
        let version = serde_json::json!({
            "assetIndex": {"id": "1.8"},
            "libraries": [
                {"name": "org.apache.logging.log4j:log4j-core:2.0-beta9", "downloads": {}}
            ]
        });
        std::fs::write(versions.join("1.8.9/1.8.9.json"), version.to_string()).unwrap();
        let config = assets.join("log_configs").join("log4j2_17-111.xml");
        let path = vec![config.display().to_string()];

        let check = || verify_installation("1.8.9", &versions, &libs, &assets, false);
        assert_eq!(check().await.unwrap().missing, path);
        std::fs::write(&config, b"other").unwrap();
        let report = check().await.unwrap();
        assert!(report.missing.is_empty());
        assert_eq!(report.corrupt, path);
    }

    #[tokio::test]
    async fn named_copies_of_legacy_assets_are_checked_and_repaired() {
        let temp = tempfile::tempdir().unwrap();
        let [versions, libs, assets] =
            ["versions", "libs", "assets"].map(|name| temp.path().join(name));
        let write = |path: PathBuf, data: &[u8]| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, data).unwrap();
        };
        let hash = sha1(b"asset");
        write(
            assets.join("objects").join(&hash[..2]).join(&hash),
            b"asset",
        );
        let index = serde_json::json!({"objects":{"a.ogg":{"hash":hash},"b.ogg":{"hash":hash}}});
        for id in ["legacy", "pre-1.6"] {
            let version = serde_json::json!({
                "id":id,"assets":id,"assetIndex":{"id":id},"libraries":[]
            });
            write(
                assets.join(format!("indexes/{id}.json")),
                index.to_string().as_bytes(),
            );
            write(
                versions.join(id).join(format!("{id}.json")),
                version.to_string().as_bytes(),
            );
            write(versions.join(id).join(format!("{id}.jar")), b"client");
        }
        let named = assets.join("virtual").join("legacy");
        write(named.join("a.ogg"), b"wrong");

        let report = verify_installation("pre-1.6", &versions, &libs, &assets, false)
            .await
            .unwrap();
        assert!(report.missing.is_empty() && report.corrupt.is_empty());

        let report = verify_installation("legacy", &versions, &libs, &assets, false)
            .await
            .unwrap();
        let path = |name: &str| vec![named.join(name).display().to_string()];
        assert_eq!(report.corrupt, path("a.ogg"));
        assert_eq!(report.missing, path("b.ogg"));

        let report = verify_installation("legacy", &versions, &libs, &assets, true)
            .await
            .unwrap();
        assert!(report.repaired && report.missing.is_empty() && report.corrupt.is_empty());
        for name in ["a.ogg", "b.ogg"] {
            assert_eq!(std::fs::read(named.join(name)).unwrap(), b"asset");
        }
    }
}
