//! What Fabric and Quilt have in common: the metadata API and the installation.

use std::path::{Path, PathBuf};

use musutils::http::HttpError;
use serde_json::{Value, json};

use crate::core::version::install::InstallOptions;
use crate::core::version::{ErrorType, with_path};

/// A loader with a metadata server like that of Fabric.
pub(crate) struct MetaLoader {
    /// The directory in `modloaders`.
    pub dir: &'static str,
    pub title: &'static str,
    /// The API with its version, without a slash at the end.
    pub api: &'static str,
}

#[cfg(any(feature = "fabric", feature = "server"))]
pub(crate) const FABRIC: MetaLoader = MetaLoader {
    dir: "fabric",
    title: "Fabric",
    api: "https://meta.fabricmc.net/v2",
};

#[cfg(any(feature = "quilt", feature = "server"))]
pub(crate) const QUILT: MetaLoader = MetaLoader {
    dir: "quilt",
    title: "Quilt",
    api: "https://meta.quiltmc.org/v3",
};

impl MetaLoader {
    /// Loader versions for a Minecraft version, in the order of the server.
    pub(crate) async fn fetch_list(&self, version_id: &str) -> Result<Vec<String>, ErrorType> {
        let url = format!("{}/versions/loader/{version_id}", self.api);
        self.parse_list(&musutils::http::get_json_str(url).await?)
    }

    /// The profile JSON of a loader version.
    async fn fetch_profile(
        &self,
        version_id: &str,
        loader_version: &str,
    ) -> Result<String, ErrorType> {
        let url = format!("{}/versions/loader/{version_id}/{loader_version}", self.api);
        let missing = match musutils::http::get_json_str(format!("{url}/profile/json")).await {
            Err(e @ HttpError::Status(404)) => e,
            other => return Ok(other?),
        };
        // The server of Quilt lacks the profiles of some versions that it lists,
        // but not what they are made of
        let profile = match musutils::http::get_json_str(url).await {
            Ok(entry) => make_profile(&serde_json::from_str(&entry)?, version_id, "client"),
            Err(HttpError::Status(404)) => None,
            Err(e) => return Err(e.into()),
        };
        match profile {
            Some(profile) => Ok(serde_json::to_string_pretty(&profile)?),
            None => Err(missing.into()),
        }
    }

    pub(crate) fn parse_list(&self, response_str: &str) -> Result<Vec<String>, ErrorType> {
        let response: Value = serde_json::from_str(response_str)?;

        let items = response.as_array().ok_or_else(|| {
            ErrorType::InvalidData(format!("expected JSON array from {} API", self.title))
        })?;

        Ok(items
            .iter()
            .filter_map(|item| item["loader"]["version"].as_str().map(|s| s.to_string()))
            .collect())
    }
}

/// Sorts versions of Quilt Loader, which its server gives in no order.
#[cfg(any(feature = "quilt", feature = "server"))]
pub(crate) fn newest_first(list: &mut [String]) {
    list.sort_by_cached_key(|v| std::cmp::Reverse(order(v)));
}

#[cfg(any(feature = "quilt", feature = "server"))]
/// `0.20.0-beta.9`: the numbers, then whether it is stable, then the beta.
fn order(version: &str) -> (Vec<u64>, bool, String, u64) {
    let (core, preview) = version.split_once('-').unwrap_or((version, ""));
    let numbers = core.split('.').map(|n| n.parse().unwrap_or(0)).collect();
    let (kind, number) = preview.split_once('.').unwrap_or((preview, ""));
    let number = number.parse().unwrap_or(0);
    (numbers, preview.is_empty(), kind.to_string(), number)
}

/// What the server of Quilt makes of a loader version, for the `client` or `server`.
pub(crate) fn make_profile(entry: &Value, version_id: &str, side: &str) -> Option<Value> {
    const QUILT_MAVEN: &str = "https://maven.quiltmc.org/repository/release/";
    const FABRIC_MAVEN: &str = "https://maven.fabricmc.net/";

    let release = entry["loader"]["version"].as_str()?;
    let library = |of: &str, maven: &str| {
        let name = entry[of]["maven"].as_str()?;
        Some(json!({"name": name, "url": maven}))
    };
    let meta = &entry["launcherMeta"];
    let mut libraries = meta["libraries"]["common"].as_array()?.clone();
    libraries.extend(
        meta["libraries"][side]
            .as_array()
            .into_iter()
            .flatten()
            .cloned(),
    );
    libraries.push(library("loader", QUILT_MAVEN)?);
    // Minecraft is not obfuscated since 26.1 and has no mappings
    libraries.extend(library("hashed", QUILT_MAVEN));
    libraries.extend(library("intermediary", FABRIC_MAVEN));
    Some(json!({
        "id": format!("quilt-loader-{release}-{version_id}"),
        "inheritsFrom": version_id,
        "type": "release",
        "mainClass": meta["mainClass"][side].as_str()?,
        "arguments": {
            "game": [],
            "jvm": ["-XX:+UnlockDiagnosticVMOptions", "-XX:-UseBASE64Intrinsics"],
        },
        "libraries": libraries,
    }))
}

pub(crate) async fn install(
    loader: &MetaLoader,
    version_id: String,
    loader_version: String,
    versions_path_option: Option<PathBuf>,
    libs_path_option: Option<PathBuf>,
    assets_path_option: Option<PathBuf>,
) -> Result<(), ErrorType> {
    if !crate::core::safe_name(&version_id) || !crate::core::safe_name(&loader_version) {
        return Err(ErrorType::InvalidData("invalid version identifier".into()));
    }
    let soft = true;
    let iclient = true;
    let ilibs = true;
    let iassets = true;
    let alibs = 150;
    let aassets = 350;
    let json_path = None;

    let base = crate::core::version::install::install(&InstallOptions {
        version_id: Some(version_id.clone()),
        json_path,
        versions_path: versions_path_option.clone(),
        libs_path: libs_path_option.clone(),
        assets_path: assets_path_option.clone(),
        soft,
        iclient,
        ilibs,
        iassets,
        alibs,
        aassets,
        ..InstallOptions::default()
    })
    .await;

    // Failed downloads and Java of the base version are returned at the end, the install goes on
    let mut java_error = None;
    let (mut failed_libraries, failed_assets) = match base {
        Ok(()) => (0, 0),
        Err(ErrorType::Incomplete { libraries, assets }) => (libraries, assets),
        Err(e @ ErrorType::Java(_)) => {
            java_error = Some(e);
            (0, 0)
        }
        Err(e) => return Err(e),
    };

    let (_, _, _, versions_path, libs_path, _) =
        crate::core::version::install::resolve_installation_paths(
            versions_path_option,
            libs_path_option,
            assets_path_option,
        )?;

    match install_loader(
        loader,
        &versions_path,
        &libs_path,
        &version_id,
        &loader_version,
    )
    .await
    {
        Ok(()) => {}
        Err(ErrorType::Incomplete { libraries, .. }) => failed_libraries += libraries,
        Err(e) => return Err(e),
    }

    if failed_libraries > 0 || failed_assets > 0 {
        return Err(ErrorType::Incomplete {
            libraries: failed_libraries,
            assets: failed_assets,
        });
    }
    match java_error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// The loader part of [`install`]: the profile JSON and its libraries. Prints nothing.
pub(crate) async fn install_loader(
    loader: &MetaLoader,
    versions_path: &Path,
    libs_path: &Path,
    version_id: &str,
    loader_version: &str,
) -> Result<(), ErrorType> {
    let _lock = crate::core::dir_lock::shared(&[versions_path, libs_path]).await;
    let profile_dir = versions_path
        .join("modloaders")
        .join(loader.dir)
        .join(version_id);

    musutils::fs::create_dir_all(&profile_dir).map_err(with_path(&profile_dir))?;

    let loader_libs_dir = libs_path.join("modloaders").join(loader.dir);

    musutils::fs::create_dir_all(&loader_libs_dir).map_err(with_path(&loader_libs_dir))?;

    let json_str = loader.fetch_profile(version_id, loader_version).await?;

    let json_file_path = profile_dir.join(format!("{loader_version}.json"));

    musutils::fs::write(&json_file_path, &json_str).map_err(with_path(&json_file_path))?;

    let parsed_json: Value = serde_json::from_str(&json_str)?;

    crate::core::version::install::download_libraries(&parsed_json, &loader_libs_dir, "", 150, true)
        .await
        .map_err(|errors| ErrorType::Incomplete {
            libraries: errors.len(),
            assets: 0,
        })
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};

    use super::*;

    /// A version without a profile, as the server describes it, made shorter.
    const LISTED: &str = r#"{"loader":{"maven":"org.quiltmc:quilt-loader:0.30.2","version":"0.30.2"},
        "launcherMeta":{"version":2,"libraries":{"client":[],"common":[
        {"name":"org.quiltmc:quilt-config:1.3.3","url":"https://maven.quiltmc.org/repository/release/"}]},
        "mainClass":{"client":"org.quiltmc.loader.impl.launch.knot.KnotClient"}}}"#;

    /// Answers with the profile, and with `jar` for everything else.
    fn serve(profile: String) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let profile = profile.replace("BASE", &base);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let request = lines.next().unwrap().unwrap();
                while lines.next().is_some_and(|line| !line.unwrap().is_empty()) {}
                let path = request.split(' ').nth(1).unwrap_or_default();
                let (status, body) = match path {
                    "/v3/versions/loader/1.20.1/0.26.4/profile/json" => (200, profile.as_str()),
                    "/v3/versions/loader/26.4.1/0.30.2" => (200, LISTED),
                    path if path.ends_with(".jar") => (200, "jar"),
                    _ => (404, ""),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        base
    }

    #[tokio::test]
    async fn a_quilt_profile_is_installed_with_its_libraries() {
        let profile = r#"{"id":"quilt-loader-0.26.4-1.20.1","inheritsFrom":"1.20.1",
            "mainClass":"org.quiltmc.loader.impl.launch.knot.KnotClient","libraries":[
            {"name":"org.quiltmc:quilt-loader:0.26.4","url":"BASE/quilt/"},
            {"name":"net.fabricmc:intermediary:1.20.1","url":"BASE/fabric/"}]}"#;
        let loader = MetaLoader {
            dir: "quilt",
            title: "Quilt",
            api: Box::leak(format!("{}/v3", serve(profile.into())).into_boxed_str()),
        };
        let temp = tempfile::tempdir().unwrap();
        let (versions, libs) = (temp.path().join("versions"), temp.path().join("libs"));
        install_loader(&loader, &versions, &libs, "1.20.1", "0.26.4")
            .await
            .unwrap();
        let file = versions.join("modloaders/quilt/1.20.1/0.26.4.json");
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(json["id"], "quilt-loader-0.26.4-1.20.1");
        for jar in [
            "org/quiltmc/quilt-loader/0.26.4/quilt-loader-0.26.4.jar",
            "net/fabricmc/intermediary/1.20.1/intermediary-1.20.1.jar",
        ] {
            let path = libs.join("modloaders/quilt").join(jar);
            assert_eq!(std::fs::read(path).unwrap(), b"jar", "{jar}");
        }
        assert!(
            install_loader(&loader, &versions, &libs, "1.20.1", "0.1")
                .await
                .is_err()
        );
        assert!(!versions.join("modloaders/quilt/1.20.1/0.1.json").exists());
    }

    #[tokio::test]
    async fn a_missing_profile_is_made_from_the_listed_version() {
        let loader = MetaLoader {
            dir: "quilt",
            title: "Quilt",
            api: Box::leak(format!("{}/v3", serve(String::new())).into_boxed_str()),
        };
        let profile = loader.fetch_profile("26.4.1", "0.30.2").await.unwrap();
        let profile: Value = serde_json::from_str(&profile).unwrap();
        assert_eq!(profile["id"], "quilt-loader-0.30.2-26.4.1");
        assert_eq!(profile["inheritsFrom"], "26.4.1");
        assert_eq!(
            profile["mainClass"],
            "org.quiltmc.loader.impl.launch.knot.KnotClient"
        );
        let libraries = profile["libraries"].as_array().unwrap();
        let names: Vec<&str> = libraries
            .iter()
            .filter_map(|l| l["name"].as_str())
            .collect();
        assert_eq!(
            names,
            [
                "org.quiltmc:quilt-config:1.3.3",
                "org.quiltmc:quilt-loader:0.30.2"
            ]
        );

        let mut mapped: Value = serde_json::from_str(LISTED).unwrap();
        mapped["hashed"] = json!({"maven": "org.quiltmc:hashed:1.21.11"});
        mapped["intermediary"] = json!({"maven": "net.fabricmc:intermediary:1.21.11"});
        let profile = make_profile(&mapped, "1.21.11", "client").unwrap();
        assert_eq!(profile["libraries"].as_array().unwrap().len(), 4);

        // For a server, which has another main class
        mapped["launcherMeta"]["mainClass"]["server"] = json!("KnotServer");
        let server = make_profile(&mapped, "1.21.11", "server").unwrap();
        assert_eq!(server["mainClass"], "KnotServer");

        let missing = loader.fetch_profile("26.4.1", "9.9").await.unwrap_err();
        assert!(matches!(missing, ErrorType::Http(HttpError::Status(404))));
    }

    #[test]
    fn parse_list_not_an_array_names_the_loader() {
        let loader = MetaLoader {
            dir: "quilt",
            title: "Quilt",
            api: "",
        };
        let err = loader.parse_list(r#"{"code":"not_found"}"#).unwrap_err();
        assert!(matches!(err, ErrorType::InvalidData(ref m) if m.contains("Quilt")));
    }
}
