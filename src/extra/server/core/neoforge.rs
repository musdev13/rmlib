//! NeoForge: its installer makes the server from that of Mojang and writes the
//! arguments that start it.

use std::path::Path;
use std::process::Command;

use super::net::{self, Failure, RemoteFile, Sources, Stage};
use super::{CoreBuild, Launch, Order};
use crate::core::rename::rename_dir;
use crate::extra::installer::{InstallerOutput, run_and_collect};
use crate::extra::neoforge_meta::{artifact, installer_url, list_url, parse_list};
use crate::extra::server::ServerEvent;
use crate::extra::server::install::Events;

/// In the stage, for what is not a file of the server.
pub(super) const WORK: &str = ".work";

pub(super) async fn builds(sources: &Sources, version: &str) -> Result<Vec<CoreBuild>, Failure> {
    let Some((url, prefix)) = list_url(&sources.neoforge, version) else {
        return Ok(Vec::new());
    };
    let Some(xml) = net::text(&url).await? else {
        return Ok(Vec::new());
    };
    let list = parse_list(&xml, &prefix).map_err(|e| e.to_string())?;
    let build = |id: String| CoreBuild {
        stable: !id.contains('-') || crate::extra::neoforge_meta::is_forge_named(&id),
        id,
    };
    Ok(list.into_iter().map(build).collect())
}

pub(super) async fn stage(
    order: &Order<'_>,
    stage: &mut Stage,
    events: Events<'_>,
) -> Result<Launch, Failure> {
    let build = order.resolved.build.id.as_str();
    let url = installer_url(&order.sources.neoforge, build);
    let sums = net::maven_hashes(&url).await?;
    let size = None;
    events(ServerEvent::DownloadingServer {
        version: order.version.to_string(),
        bytes: size,
    });
    let installer = format!("{WORK}/installer.jar");
    let before = stage.files.len();
    stage
        .fetch(&RemoteFile { url, sums, size }, &installer)
        .await?;
    // Not a file of the server
    stage.files.truncate(before);

    events(ServerEvent::RunningInstaller { core: order.core });
    let work = stage.path(WORK);
    let failed = |path: &Path| {
        let path = path.display().to_string();
        move |e: std::io::Error| format!("{path}: {e}")
    };
    let made = work.join("server");
    std::fs::create_dir(&made).map_err(failed(&made))?;
    let mut command = Command::new(order.java);
    command
        .current_dir(&work)
        .args(["-jar", "installer.jar", "--installServer", "server"]);
    run_and_collect(command, InstallerOutput::Silent, "NeoForge installer")
        .await
        .map_err(|e| e.to_string())?;

    // The rest are scripts, which are not used
    let libraries = stage.path("libraries");
    rename_dir(&made.join("libraries"), &libraries).map_err(failed(&libraries))?;
    let arguments = format!("libraries/net/neoforged/{}/{build}", artifact(build));
    if !stage.path(&arguments).join(arguments_file()).is_file() {
        return Err(format!("its installer did not write {}", arguments_file()));
    }
    let mut files = Vec::new();
    list(&libraries, "libraries/", &mut files).map_err(failed(&libraries))?;
    files.sort();
    stage.files.extend(files);
    Ok(Launch::ArgumentsIn(arguments))
}

pub(in crate::extra::server) fn arguments_file() -> &'static str {
    if cfg!(windows) {
        "win_args.txt"
    } else {
        "unix_args.txt"
    }
}

/// `prefix` is empty or ends with `/`.
pub(super) fn list(dir: &Path, prefix: &str, files: &mut Vec<String>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            list(&entry.path(), &format!("{name}/"), files)?;
        } else {
            files.push(name);
        }
    }
    Ok(())
}
