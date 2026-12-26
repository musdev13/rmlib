//! Fabric and Quilt: `server.jar` of Mojang, started through the loader. What is
//! needed comes from their metadata, so no installer is run.

use serde_json::Value;

use super::net::{self, Failure, RemoteFile, Sources, Stage, Sums};
use super::{CoreBuild, Launch, Order, ServerCore};
use crate::extra::fabric_meta::{make_profile, newest_first};
use crate::extra::server::ServerEvent;
use crate::extra::server::install::{Events, JAR};

fn api(sources: &Sources, core: ServerCore) -> &str {
    match core {
        ServerCore::Quilt => &sources.quilt,
        _ => &sources.fabric,
    }
}

pub(super) async fn builds(
    sources: &Sources,
    core: ServerCore,
    version: &str,
) -> Result<Vec<CoreBuild>, Failure> {
    let url = net::address(api(sources, core), &["versions", "loader", version])?;
    match net::json(&url).await? {
        Some(json) => parse(&json, core).ok_or_else(|| format!("{url}: not a list of versions")),
        None => Ok(Vec::new()),
    }
}

fn parse(json: &Value, core: ServerCore) -> Option<Vec<CoreBuild>> {
    let loaders = json.as_array()?.iter().map(|entry| &entry["loader"]);
    if core == ServerCore::Quilt {
        let mut ids: Vec<String> = loaders
            .filter_map(|loader| Some(loader["version"].as_str()?.to_string()))
            .collect();
        newest_first(&mut ids);
        let build = |id: String| CoreBuild {
            stable: !id.contains('-'),
            id,
        };
        return Some(ids.into_iter().map(build).collect());
    }
    let build = |loader: &Value| {
        Some(CoreBuild {
            id: loader["version"].as_str()?.to_string(),
            stable: loader["stable"] == true,
        })
    };
    Some(loaders.filter_map(build).collect())
}

struct Profile {
    main: String,
    args: Vec<String>,
    /// The paths in `libraries`.
    libraries: Vec<(String, RemoteFile)>,
}

/// Every name in it is checked: they become paths and arguments of Java.
fn parse_profile(json: &Value) -> Option<Profile> {
    let main = json["mainClass"].as_str()?;
    let class = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_$".contains(c))
    };
    if !main.split('.').all(class) {
        return None;
    }
    let args = json["arguments"]["jvm"].as_array();
    let args = args.into_iter().flatten().filter_map(Value::as_str);
    let libraries = json["libraries"].as_array()?.iter().map(|library| {
        let path = crate::core::types::build_maven_path(library["name"].as_str()?, None)?;
        let base = library["url"].as_str()?.trim_end_matches('/');
        // `;` and `:` would divide the class path
        let safe = crate::core::safe_relative(&path)
            && !path.contains([';', '"', '%', '?', '#'])
            && !path.contains(char::is_whitespace);
        let sum = |key: &str| Some(library[key].as_str()?.to_string());
        let file = RemoteFile {
            url: format!("{base}/{path}"),
            sums: Sums {
                sha1: sum("sha1"),
                sha256: sum("sha256"),
                md5: None,
            },
            size: library["size"].as_u64(),
        };
        safe.then_some((path, file))
    });
    Some(Profile {
        main: main.to_string(),
        // Only settings: nothing that loads other code
        args: args
            .filter(|arg| arg.starts_with("-XX:") && !arg.contains('='))
            .map(str::to_string)
            .collect(),
        libraries: libraries.collect::<Option<_>>()?,
    })
}

async fn profile(order: &Order<'_>) -> Result<Profile, Failure> {
    let build = order.resolved.build.id.as_str();
    let api = api(order.sources, order.core);
    let url = net::address(api, &["versions", "loader", order.version, build])?;
    let json = match net::json(&format!("{url}/server/json")).await? {
        Some(json) => Some(json),
        // Quilt lacks some of them, but not what they are made of
        None => {
            let entry = net::json(&url).await?;
            entry.and_then(|entry| make_profile(&entry, order.version, "server"))
        }
    };
    let json = json.ok_or_else(|| format!("{url}: no description of the server"))?;
    parse_profile(&json).ok_or_else(|| format!("{url}: a description that is not understood"))
}

pub(super) async fn stage(
    order: &Order<'_>,
    stage: &mut Stage,
    events: Events<'_>,
) -> Result<Launch, Failure> {
    let profile = profile(order).await?;
    events(ServerEvent::DownloadingServer {
        version: order.version.to_string(),
        bytes: order.game.size,
    });
    stage.fetch(&order.game, JAR).await?;
    events(ServerEvent::DownloadingLibraries {
        count: profile.libraries.len(),
    });
    let mut libraries = Vec::new();
    for (path, mut file) in profile.libraries {
        if file.sums.is_empty() {
            file.sums = net::maven_hashes(&file.url).await?;
        }
        let path = format!("libraries/{path}");
        stage.fetch(&file, &path).await?;
        libraries.push(path);
    }
    Ok(Launch::Classpath {
        main: profile.main,
        libraries,
        args: profile.args,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn fabric_and_quilt_mark_stable_versions_differently() {
        let fabric = json!([
            {"loader": {"version": "0.20.1", "stable": false}, "intermediary": {}},
            {"loader": {"version": "0.20.0", "stable": true}}, {}]);
        let list = parse(&fabric, ServerCore::Fabric).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(super::super::default_build(&list).unwrap().id, "0.20.0");
        let quilt = json!([
            {"loader": {"version": "0.20.0-beta.9"}}, {"loader": {"version": "0.29.1"}},
            {"loader": {"version": "0.30.0-beta.1"}}]);
        let list = parse(&quilt, ServerCore::Quilt).unwrap();
        assert_eq!(list[0].id, "0.30.0-beta.1");
        assert_eq!(super::super::default_build(&list).unwrap().id, "0.29.1");
        assert!(parse(&json!({}), ServerCore::Fabric).is_none());
    }

    #[test]
    fn a_profile_cannot_lead_out_of_the_libraries() {
        let profile = |main: &str, name: &str| {
            parse_profile(&json!({"mainClass": main,
                "arguments": {"game": [], "jvm": ["-XX:-UseBASE64Intrinsics", "-javaagent:a.jar",
                    "-XX:OnError=sh"]},
                "libraries": [{"name": name, "url": "https://maven.fabricmc.net/", "sha1": "ab"}]}))
        };
        let main = "net.fabricmc.loader.impl.launch.knot.KnotServer";
        let good = profile(main, "net.fabricmc:sponge-mixin:0.16.3+mixin.0.8.7").unwrap();
        let (path, file) = &good.libraries[0];
        assert_eq!(
            path,
            "net/fabricmc/sponge-mixin/0.16.3+mixin.0.8.7/sponge-mixin-0.16.3+mixin.0.8.7.jar"
        );
        assert_eq!(file.url, format!("https://maven.fabricmc.net/{path}"));
        assert_eq!(good.args, ["-XX:-UseBASE64Intrinsics"]);
        for (main, name) in [
            ("-jar", "a:b:1"),
            ("a..b", "a:b:1"),
            (main, "a:b"),
            (main, "a:..:1"),
            (main, "a:b/../../../c:1"),
            (main, "a:b;c:1"),
            (main, "/etc:b:1"),
        ] {
            assert!(profile(main, name).is_none(), "{main} {name}");
        }
    }
}
