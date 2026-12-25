//! What instances and servers have in common for NeoForge: its versions and running
//! its installer.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, ExitStatus, Stdio};

use roxmltree::Document;

use crate::core::version::ErrorType;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) const MAVEN_URL: &str = "https://maven.neoforged.net/releases";
/// How much of the installer log goes into the error.
const TAIL_LINES: usize = 40;
const TAIL_LINE_BYTES: usize = 500;

/// Where the output of the NeoForge installer goes. Its end is part of the error either way.
#[derive(Debug, Clone, Copy)]
pub(crate) enum InstallerOutput {
    /// To the launcher's stderr.
    #[cfg_attr(not(feature = "neoforge"), allow(dead_code))]
    Stderr,
    /// Nowhere.
    #[cfg_attr(not(feature = "instances"), allow(dead_code))]
    Silent,
}

/// Where the versions for `version_id` are listed, and what they begin with. `None`
/// for a version without such: a snapshot.
pub(crate) fn list_url(maven_url: &str, version_id: &str) -> Option<(String, String)> {
    let prefix = version_prefix(version_id)?;
    let artifact = artifact(&prefix);
    let url = format!("{maven_url}/net/neoforged/{artifact}/maven-metadata.xml");
    Some((url, prefix))
}

/// The versions that begin with `prefix`, newest first.
pub(crate) fn parse_list(response_str: &str, prefix: &str) -> Result<Vec<String>, ErrorType> {
    let doc = Document::parse(response_str)
        .map_err(|e| ErrorType::InvalidData(format!("failed to parse NeoForge XML: {e}")))?;

    Ok(doc
        .descendants()
        .filter(|n| n.has_tag_name("version"))
        .filter_map(|n| n.text())
        // `+snapshot-1`: made for a snapshot of Minecraft, not for the release
        .filter(|v| v.starts_with(prefix) && !v.contains('+'))
        .map(|v| v.to_string())
        .rev()
        .collect())
}

/// `21.1.` for 1.21.1, `26.4.1.` for 26.4.1 and `26.4.0.` for 26.4.
fn version_prefix(version_id: &str) -> Option<String> {
    if version_id == "1.20.1" {
        return Some(FORGE_NAMED.into());
    }
    let old = version_id.strip_prefix("1.");
    let mut numbers = Vec::new();
    for part in old.unwrap_or(version_id).split('.') {
        numbers.push(part.parse::<u32>().ok()?);
    }
    match (old.is_some(), &numbers[..]) {
        (true, [minor]) => Some(format!("{minor}.0.")),
        (true, [minor, patch]) => Some(format!("{minor}.{patch}.")),
        (false, [year, drop]) => Some(format!("{year}.{drop}.0.")),
        (false, [year, drop, patch]) => Some(format!("{year}.{drop}.{patch}.")),
        _ => None,
    }
}

/// NeoForge for 1.20.1 still has the names of Forge.
const FORGE_NAMED: &str = "1.20.1-47.1.";

pub(crate) fn is_forge_named(neoforge_version: &str) -> bool {
    neoforge_version.starts_with(FORGE_NAMED)
}

pub(crate) fn artifact(neoforge_version: &str) -> &'static str {
    if is_forge_named(neoforge_version) {
        "forge"
    } else {
        "neoforge"
    }
}

pub(crate) fn installer_url(maven_url: &str, neoforge_version: &str) -> String {
    let artifact = artifact(neoforge_version);
    format!(
        "{maven_url}/net/neoforged/{artifact}/{neoforge_version}/{artifact}-{neoforge_version}-installer.jar"
    )
}

/// Runs the installer, without blocking; its last lines are in the error.
pub(crate) async fn run_and_collect(
    command: Command,
    output: InstallerOutput,
) -> Result<(), ErrorType> {
    let (status, tail) = tokio::task::spawn_blocking(move || run_captured(command, output))
        .await
        .map_err(|e| ErrorType::Installer(e.to_string()))?
        .map_err(|e| ErrorType::Installer(format!("failed to execute java process: {e}")))?;

    if !status.success() {
        let mut message = format!("NeoForge installer exited with status: {status}");
        if !tail.is_empty() {
            message.push_str("\nlast lines of its output:\n");
            message.push_str(&tail);
        }
        return Err(ErrorType::Installer(message));
    }
    Ok(())
}

/// Runs the command with stdout and stderr in one pipe and keeps the last lines.
fn run_captured(
    mut command: Command,
    output: InstallerOutput,
) -> std::io::Result<(ExitStatus, String)> {
    let (reader, writer) = std::io::pipe()?;
    command
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer);
    // Otherwise a launcher without a console, like a GUI, opens a console window for java.exe
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    let mut child = command.spawn()?;
    // The command holds the write ends: reading would never end
    drop(command);

    let mut reader = BufReader::new(reader);
    let mut tail = VecDeque::with_capacity(TAIL_LINES);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if let InstallerOutput::Stderr = output {
            // Not `eprintln!`: a closed stderr must not stop the reading
            let _ = std::io::stderr().write_all(&line);
        }
        if tail.len() == TAIL_LINES {
            tail.pop_front();
        }
        line.truncate(TAIL_LINE_BYTES);
        tail.push_back(String::from_utf8_lossy(&line).trim_end().to_string());
    }
    // A failed read must not leave the installer blocked on a full pipe
    drop(reader);
    let status = child.wait()?;
    Ok((status, Vec::from(tail).join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_belong_to_one_minecraft_version() {
        for (version, prefix) in [
            ("1.20.1", Some("1.20.1-47.1.")),
            ("1.21", Some("21.0.")),
            ("1.21.1", Some("21.1.")),
            ("26.4", Some("26.4.0.")),
            ("26.4.1", Some("26.4.1.")),
            ("23w45a", None),
            ("26", None),
        ] {
            assert_eq!(version_prefix(version).as_deref(), prefix, "{version}");
        }
        assert_eq!(
            list_url("M", "1.20.1").unwrap().0,
            "M/net/neoforged/forge/maven-metadata.xml"
        );
        assert_eq!(
            installer_url("M", "21.1.200"),
            "M/net/neoforged/neoforge/21.1.200/neoforge-21.1.200-installer.jar"
        );
    }

    #[test]
    fn parse_list_filters_by_prefix_newest_first() {
        let xml = "<metadata><versions><version>20.1.1</version><version>20.1.2</version>\
                   <version>20.1.3+snapshot-1</version><version>21.0.1</version></versions></metadata>";
        assert_eq!(parse_list(xml, "20.1.").unwrap(), ["20.1.2", "20.1.1"]);
    }

    #[test]
    fn parse_list_invalid_xml_errors() {
        let err = parse_list("not xml", "20.1.").unwrap_err();
        assert!(matches!(err, ErrorType::InvalidData(_)), "got: {err}");
    }

    fn shell(script: &str) -> Vec<String> {
        if cfg!(windows) {
            vec!["cmd".into(), "/C".into(), script.into()]
        } else {
            vec!["sh".into(), "-c".into(), script.into()]
        }
    }

    fn command(script: &str) -> std::process::Command {
        let argv = shell(script);
        let mut command = std::process::Command::new(&argv[0]);
        command.args(&argv[1..]).current_dir(std::env::temp_dir());
        command
    }

    #[tokio::test]
    async fn a_failed_installer_returns_its_last_lines() {
        let message = async |script: &str| {
            let err = run_and_collect(command(script), InstallerOutput::Stderr)
                .await
                .unwrap_err();
            assert!(matches!(err, ErrorType::Installer(_)), "got: {err}");
            err.to_string()
        };
        let lines: String = (1..=TAIL_LINES + 2)
            .map(|n| format!("echo line{n}.&& "))
            .collect();
        let stdout = message(&(lines + "exit 3")).await;
        assert!(stdout.contains("exited with status"), "got: {stdout}");
        let last = format!("line{}.", TAIL_LINES + 2);
        assert!(stdout.contains(&last), "got: {stdout}");
        assert!(!stdout.contains("line1."), "got: {stdout}");
        let stderr = message("echo reason>&2&& exit 3").await;
        assert!(stderr.contains("reason"), "got: {stderr}");
        let ok = run_and_collect(command("exit 0"), InstallerOutput::Silent).await;
        assert!(ok.is_ok());
    }
}
