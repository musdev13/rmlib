//! Forge: its installer makes the server from that of Mojang. Since 1.17 it writes the
//! arguments that start it, before that there is a JAR to start.

use std::io::Read;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use super::neoforge::{WORK, arguments_file, list};
use super::net::{self, Failure, RemoteFile, Sources, Stage};
use super::{CoreBuild, Launch, Order};
use crate::extra::forge_meta::{Release, check_supported, installer_url, list_url, parse_list};
use crate::extra::installer::{InstallerOutput, run_and_collect};
use crate::extra::server::ServerEvent;
use crate::extra::server::install::Events;

const MAX_PROFILE: u64 = 8 * 1024 * 1024;

async fn releases(sources: &Sources, version: &str) -> Result<Vec<Release>, Failure> {
    check_supported(version).map_err(|e| e.to_string())?;
    let Some(xml) = net::text(&list_url(&sources.forge)).await? else {
        return Ok(Vec::new());
    };
    parse_list(&xml, version).map_err(|e| e.to_string())
}

pub(super) async fn builds(sources: &Sources, version: &str) -> Result<Vec<CoreBuild>, Failure> {
    let build = |release: Release| CoreBuild {
        id: release.version,
        stable: true,
    };
    let list = releases(sources, version).await?;
    Ok(list.into_iter().map(build).collect())
}

/// Where the installer looks for the server of Mojang.
fn game_path(installer: &Path, version: &str) -> Result<String, Failure> {
    let failed = |e: &dyn std::fmt::Display| format!("its installer: {e}");
    let file = std::fs::File::open(installer).map_err(|e| failed(&e))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| failed(&e))?;
    let entry = archive.by_name("install_profile.json");
    let mut entry = entry.map_err(|e| failed(&e))?.take(MAX_PROFILE);
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).map_err(|e| failed(&e))?;
    let profile: Value = serde_json::from_slice(&bytes).map_err(|e| failed(&e))?;
    // Those up to 1.16.5 do not name it
    let path = profile["serverJarPath"].as_str();
    let path = path.unwrap_or("minecraft_server.{MINECRAFT_VERSION}.jar");
    Ok(path
        .replace("{LIBRARY_DIR}", "libraries")
        .replace("{MINECRAFT_VERSION}", version))
}

pub(super) async fn stage(
    order: &Order<'_>,
    stage: &mut Stage,
    events: Events<'_>,
) -> Result<Launch, Failure> {
    let build = order.resolved.build.id.as_str();
    let releases = releases(order.sources, order.version).await?;
    let release = releases.into_iter().find(|r| r.version == build);
    let full = release.ok_or("the chosen version is gone")?.full;
    let url = installer_url(&order.sources.forge, &full);
    let sums = net::maven_hashes(&url).await?;
    let size = None;
    events(ServerEvent::DownloadingServer {
        version: order.version.to_string(),
        bytes: size,
    });
    let before = stage.files.len();
    let installer = format!("{WORK}/installer.jar");
    stage
        .fetch(&RemoteFile { url, sums, size }, &installer)
        .await?;
    // Checked, and the installer does not download it again
    let game = game_path(&stage.path(&installer), order.version)?;
    stage
        .fetch(&order.game, &format!("{WORK}/server/{game}"))
        .await?;
    // Not files of the server yet
    stage.files.truncate(before);

    events(ServerEvent::RunningInstaller { core: order.core });
    let made = stage.path(WORK).join("server");
    let failed = |path: &Path| {
        let path = path.display().to_string();
        move |e: std::io::Error| format!("{path}: {e}")
    };
    let mut command = Command::new(order.java);
    command
        .current_dir(&made)
        // Old ones take no directory
        .args(["-jar", "../installer.jar", "--installServer"]);
    run_and_collect(command, InstallerOutput::Silent, "Forge installer")
        .await
        .map_err(|e| e.to_string())?;

    let mut files = Vec::new();
    list(&made, "", &mut files).map_err(failed(&made))?;
    // The rest are scripts, which are not used, and logs
    files.retain(|file| match file.split_once('/') {
        Some((top, _)) => top == "libraries",
        None => file.ends_with(".jar"),
    });
    let arguments = format!("libraries/net/minecraftforge/forge/{full}");
    let launch = if files.contains(&format!("{arguments}/{}", arguments_file())) {
        Launch::ArgumentsIn(arguments)
    } else {
        let jar = files
            .iter()
            .find(|file| !file.contains('/') && file.contains("forge") && file.contains(build));
        Launch::File(
            jar.ok_or("its installer did not write a JAR to start")?
                .clone(),
        )
    };
    for file in &files {
        let (from, to) = (made.join(file), stage.path(file));
        let dir = to.parent().unwrap_or(&to);
        std::fs::create_dir_all(dir).map_err(failed(dir))?;
        std::fs::rename(&from, &to).map_err(failed(&to))?;
    }
    files.sort();
    stage.files.extend(files);
    Ok(launch)
}
