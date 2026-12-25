//! Paper, Folia and Purpur: one jar, which makes the server from that of Mojang at its
//! first start. It would download that by itself; here it finds it in `cache`, so
//! that a start needs no network.

use std::io::Read;
use std::path::Path;

use serde_json::Value;

use super::net::{self, Failure, RemoteFile, Sources, Stage, Sums};
use super::{CoreBuild, Launch, Order, ServerCore};
use crate::extra::server::ServerEvent;
use crate::extra::server::install::{Events, JAR};

/// When it was made, and its file.
type Details = (String, Option<RemoteFile>);

pub(super) async fn paper_builds(
    sources: &Sources,
    core: ServerCore,
    version: &str,
) -> Result<Vec<(CoreBuild, Details)>, Failure> {
    let parts = ["projects", core.as_str(), "versions", version, "builds"];
    let url = net::address(&sources.fill, &parts)?;
    match net::json(&url).await? {
        Some(json) => parse_paper(&json).ok_or_else(|| format!("{url}: not a list of builds")),
        None => Ok(Vec::new()),
    }
}

fn parse_paper(json: &Value) -> Option<Vec<(CoreBuild, Details)>> {
    let builds = json.as_array()?.iter().filter_map(|entry| {
        let build = CoreBuild {
            id: entry["id"].as_u64()?.to_string(),
            stable: matches!(entry["channel"].as_str()?, "STABLE" | "RECOMMENDED"),
        };
        let file = &entry["downloads"]["server:default"];
        let file = RemoteFile {
            url: file["url"].as_str()?.to_string(),
            sums: Sums {
                sha256: Some(file["checksums"]["sha256"].as_str()?.to_string()),
                ..Sums::default()
            },
            size: file["size"].as_u64(),
        };
        let built = entry["time"].as_str().unwrap_or_default().to_string();
        Some((build, (built, Some(file))))
    });
    Some(builds.collect())
}

pub(super) async fn purpur_builds(
    sources: &Sources,
    version: &str,
) -> Result<Vec<CoreBuild>, Failure> {
    let url = net::address(&sources.purpur, &["purpur", version])?;
    // Else the builds are only numbers, also those that failed
    let url = format!("{url}?detailed=true");
    let Some(json) = net::json(&url).await? else {
        return Ok(Vec::new());
    };
    let project = net::json(&net::address(&sources.purpur, &["purpur"])?).await?;
    let stable = purpur_is_stable(&project.unwrap_or_default(), version);
    parse_purpur(&json, stable).ok_or_else(|| format!("{url}: not a list of builds"))
}

/// Purpur does not mark its builds, but names the version that is current. Those that
/// it lists after that one are still being worked on.
fn purpur_is_stable(project: &Value, version: &str) -> bool {
    let position = |wanted: &str| {
        let versions = project["versions"].as_array()?;
        versions.iter().position(|v| v == wanted)
    };
    let current = project["metadata"]["current"].as_str().and_then(position);
    match (position(version), current) {
        (Some(this), Some(current)) => this <= current,
        _ => true,
    }
}

/// The server has them oldest first.
fn parse_purpur(json: &Value, stable: bool) -> Option<Vec<CoreBuild>> {
    let all = json["builds"]["all"].as_array()?;
    let built = all.iter().rev().filter(|b| b["result"] == "SUCCESS");
    let ids = built.filter_map(|b| b["build"].as_str());
    let build = |id: &str| CoreBuild {
        id: id.to_string(),
        stable,
    };
    Some(ids.map(build).collect())
}

pub(super) async fn purpur_file(
    sources: &Sources,
    version: &str,
    build: &str,
) -> Result<(String, RemoteFile), Failure> {
    let url = net::address(&sources.purpur, &["purpur", version, build])?;
    let json = net::json(&url).await?.unwrap_or_default();
    let Some(md5) = json["md5"].as_str().filter(|_| json["result"] == "SUCCESS") else {
        return Err(format!("{url}: this build has no file"));
    };
    let file = RemoteFile {
        url: format!("{url}/download"),
        sums: Sums {
            md5: Some(md5.to_string()),
            ..Sums::default()
        },
        size: None,
    };
    // Milliseconds since 1970, written like the dates of the others where it matters
    let built = json["timestamp"].as_u64().unwrap_or_default() / 1000;
    let built = if built >= LOG4J_FIXED.1 {
        LOG4J_FIXED.0
    } else {
        ""
    };
    Ok((built.to_string(), file))
}

/// Builds from this day on have a Log4j without Log4Shell, also those for old
/// versions of Minecraft, but not Paper's only one for 1.7.10: as a date and in
/// seconds since 1970.
const LOG4J_FIXED: (&str, u64) = ("2021-12-15", 1_639_526_400);

/// Whether a build that was made then has that Log4j, if it is one for 1.8 or newer.
pub(in crate::extra::server) fn has_fixed_log4j(built: &str) -> bool {
    built >= LOG4J_FIXED.0
}

pub(super) async fn stage(
    order: &Order<'_>,
    stage: &mut Stage,
    events: Events<'_>,
) -> Result<Launch, Failure> {
    let Some(file) = &order.resolved.file else {
        return Err("no file to download".into());
    };
    events(ServerEvent::DownloadingServer {
        version: order.version.to_string(),
        bytes: file.size,
    });
    stage.fetch(file, JAR).await?;
    let staged = stage.path(JAR);
    let jar = match staged.is_file() {
        true => staged,
        // In its place already
        false => stage.server_path(JAR),
    };
    if let Some((original, name)) = original(&jar)? {
        stage.fetch(&original, &format!("cache/{name}")).await?;
    }
    Ok(Launch::Jar)
}

/// The file of Mojang that a jar is made from, and its name in `cache`.
fn original(jar: &Path) -> Result<Option<(RemoteFile, String)>, Failure> {
    let failed = |e: &dyn std::fmt::Display| format!("{JAR}: {e}");
    let file = std::fs::File::open(jar).map_err(|e| failed(&e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| failed(&e))?;
    let mut read = |name: &str| {
        let mut text = String::new();
        let entry = zip.by_name(name).ok()?;
        entry.take(64 * 1024).read_to_string(&mut text).ok()?;
        Some(text)
    };
    let found = match read("META-INF/download-context") {
        Some(line) => parse_context(&line),
        // Before 1.17.1
        None => match read("patch.properties") {
            Some(text) => parse_patch(&text),
            None => return Ok(None),
        },
    };
    let (sha256, url, name) = found.ok_or_else(|| failed(&"does not name its original"))?;
    let sums = Sums {
        sha256: Some(sha256),
        ..Sums::default()
    };
    let size = None;
    Ok(Some((RemoteFile { url, sums, size }, name)))
}

/// The SHA-256, the address and the name, with tabs between them.
fn parse_context(line: &str) -> Option<(String, String, String)> {
    let mut parts = line.trim_end().split('\t').map(str::to_string);
    let found = (parts.next()?, parts.next()?, parts.next()?);
    crate::core::safe_name(&found.2).then_some(found)
}

fn parse_patch(text: &str) -> Option<(String, String, String)> {
    let value = |key: &str| {
        let mut lines = text.lines().filter_map(|line| line.split_once('='));
        let (_, value) = lines.find(|(name, _)| *name == key)?;
        Some(value.trim().replace('\\', ""))
    };
    let name = format!("mojang_{}.jar", value("version")?);
    let found = (value("originalHash")?, value("sourceUrl")?, name);
    crate::core::safe_name(&found.2).then_some(found)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn builds_of_paper_have_channels() {
        let entry = |id: u32, channel: &str| {
            json!({"id": id, "time": "2025-03-28T16:16:41.212Z", "channel": channel, "commits": [],
                "downloads": {"server:default": {"name": "paper-1.21.1-133.jar",
                    "checksums": {"sha256": "39bd8c00"}, "size": 49394394, "url": "https://x/a.jar"}}})
        };
        let list = parse_paper(&json!([
            entry(3, "ALPHA"),
            entry(2, "BETA"),
            entry(1, "STABLE"),
            {"id": 0, "channel": "STABLE", "downloads": {}},
        ]));
        let list = list.unwrap();
        let builds: Vec<_> = list
            .iter()
            .map(|(b, _)| (b.id.as_str(), b.stable))
            .collect();
        assert_eq!(builds, [("3", false), ("2", false), ("1", true)]);
        let (built, file) = &list[0].1;
        assert!(built.starts_with("2025-03-28"));
        let file = file.as_ref().unwrap();
        assert_eq!(file.size, Some(49_394_394));
        assert_eq!(file.sums.sha256.as_deref(), Some("39bd8c00"));
        assert!(parse_paper(&json!({"ok": false})).is_none());
    }

    #[test]
    fn versions_after_the_current_one_of_purpur_are_unstable() {
        let project = json!({"project": "purpur", "metadata": {"current": "26.3"},
            "versions": ["1.21.1", "26.3", "26.4"]});
        for (version, stable) in [("1.21.1", true), ("26.3", true), ("26.4", false)] {
            assert_eq!(purpur_is_stable(&project, version), stable, "{version}");
        }
        assert!(purpur_is_stable(&Value::Null, "26.4"));
        let entry = |build: &str, result: &str| json!({"build": build, "result": result});
        let version = json!({"builds": {"all": [entry("9", "SUCCESS"), entry("10", "SUCCESS"),
            entry("11", "FAILURE")]}});
        let builds = parse_purpur(&version, true).unwrap();
        assert_eq!((builds[0].id.as_str(), builds.len()), ("10", 2));
    }

    #[test]
    fn old_builds_do_not_keep_their_own_log_configuration() {
        // Paper 1.16.4 #416 and 1.12.2 #1620, Purpur 1.16.5 #1171
        for (built, fixed) in [
            ("2021-01-15T17:43:58Z", false),
            ("2021-12-20T1", true),
            ("", false),
        ] {
            assert_eq!(has_fixed_log4j(built), fixed, "{built}");
        }
    }

    #[test]
    fn the_original_is_found_in_old_and_new_jars() {
        let new =
            "e3bc\thttps://piston-data.mojang.com/v1/objects/5935/server.jar\tmojang_1.21.1.jar";
        let (hash, url, name) = parse_context(new).unwrap();
        assert_eq!(
            (hash.as_str(), name.as_str()),
            ("e3bc", "mojang_1.21.1.jar")
        );
        assert!(url.ends_with("/5935/server.jar"));
        assert!(parse_context("e3bc\thttps://x\t../a").is_none());
        let old = "#Fri Jan 15 2021\nversion=1.16.4\npatchedHash=12A8\n\
            sourceUrl=https\\://launcher.mojang.com/v1/objects/3513/server.jar\noriginalHash=444D\n";
        let (hash, url, name) = parse_patch(old).unwrap();
        assert_eq!(
            (hash.as_str(), name.as_str()),
            ("444D", "mojang_1.16.4.jar")
        );
        assert_eq!(
            url,
            "https://launcher.mojang.com/v1/objects/3513/server.jar"
        );
    }
}
