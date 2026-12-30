//! What NeoForge and Forge have in common: installing the game and running an installer.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
#[cfg(any(feature = "neoforge", feature = "forge"))]
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use crate::core::terminal::{decode, sanitize};
use crate::core::version::ErrorType;
#[cfg(any(feature = "neoforge", feature = "forge"))]
use crate::core::version::install::InstallOptions;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// How much of the installer log goes into the error.
const TAIL_LINES: usize = 40;
const TAIL_LINE_BYTES: usize = 500;

/// Where the output of an installer goes. Its end is part of the error either way.
#[derive(Debug, Clone, Copy)]
pub(crate) enum InstallerOutput {
    /// To the launcher's stderr.
    #[cfg_attr(not(any(feature = "neoforge", feature = "forge")), allow(dead_code))]
    Stderr,
    /// Nowhere.
    #[cfg_attr(not(feature = "instances"), allow(dead_code))]
    Silent,
}

#[cfg(any(feature = "neoforge", feature = "forge"))]
pub(crate) struct Game {
    pub versions_path: PathBuf,
    pub libs_path: PathBuf,
    pub java: PathBuf,
    error: Option<ErrorType>,
}

#[cfg(any(feature = "neoforge", feature = "forge"))]
impl Game {
    pub(crate) async fn install(
        version_id: &str,
        versions_path_option: Option<PathBuf>,
        libs_path_option: Option<PathBuf>,
        assets_path_option: Option<PathBuf>,
    ) -> Result<Self, ErrorType> {
        let base = crate::core::version::install::install(&InstallOptions {
            version_id: Some(version_id.to_string()),
            versions_path: versions_path_option.clone(),
            libs_path: libs_path_option.clone(),
            assets_path: assets_path_option.clone(),
            ..InstallOptions::default()
        })
        .await;
        // Failed downloads and Java of the base version are returned at the end, the install goes on
        let error = failed_downloads(base)?;
        let (_, _, _, versions_path, libs_path, _) =
            crate::core::version::install::resolve_installation_paths(
                versions_path_option,
                libs_path_option,
                assets_path_option,
            )?;
        let java = installed_java(&versions_path, version_id).unwrap_or_else(|| "java".into());
        Ok(Self {
            versions_path,
            libs_path,
            java,
            error,
        })
    }

    pub(crate) fn finish(self, loader: Result<(), ErrorType>) -> Result<(), ErrorType> {
        match (loader, self.error) {
            (Err(e), error) => Err(installer_error(e, error)),
            (Ok(()), Some(e)) => Err(e),
            (Ok(()), None) => Ok(()),
        }
    }
}

// Stays `Installer`: a `Java` error means that the loader is installed
#[cfg(any(feature = "neoforge", feature = "forge"))]
fn installer_error(error: ErrorType, base_error: Option<ErrorType>) -> ErrorType {
    match (error, base_error) {
        (ErrorType::Installer(message), Some(ErrorType::Java(reason))) => {
            ErrorType::Installer(format!("{message}\n{reason}"))
        }
        (error, _) => error,
    }
}

#[cfg(any(feature = "neoforge", feature = "forge"))]
fn failed_downloads(base: Result<(), ErrorType>) -> Result<Option<ErrorType>, ErrorType> {
    match base {
        Ok(()) => Ok(None),
        Err(e @ (ErrorType::Incomplete { .. } | ErrorType::Java(_))) => Ok(Some(e)),
        Err(e) => Err(e),
    }
}

#[cfg(any(feature = "neoforge", feature = "forge"))]
fn installed_java(versions_path: &Path, version_id: &str) -> Option<PathBuf> {
    let json_path = versions_path
        .join(version_id)
        .join(format!("{version_id}.json"));
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(json_path).ok()?).ok()?;
    let runtime_path = crate::core::config::Paths::load().ok()?.runtime_pathbuf();
    let req = crate::core::java::required_java(&json);
    crate::core::java::find_java(&req.component, &runtime_path)
}

/// Runs the installer, without blocking; its last lines are in the error.
pub(crate) async fn run_and_collect(
    command: Command,
    output: InstallerOutput,
    what: &str,
) -> Result<(), ErrorType> {
    let (status, tail) = tokio::task::spawn_blocking(move || run_captured(command, output))
        .await
        .map_err(|e| ErrorType::Installer(e.to_string()))?
        .map_err(|e| ErrorType::Installer(format!("failed to execute java process: {e}")))?;

    if !status.success() {
        let mut message = format!("{what} exited with status: {status}");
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
            let _ = writeln!(std::io::stderr(), "{}", sanitize(&decode(&line)));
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

    #[cfg(any(feature = "neoforge", feature = "forge"))]
    #[test]
    fn failed_downloads_do_not_stop_the_install() {
        let incomplete = ErrorType::Incomplete {
            libraries: 0,
            assets: 1,
        };
        assert!(failed_downloads(Ok(())).unwrap().is_none());
        assert!(failed_downloads(Err(incomplete)).unwrap().is_some());
        assert!(
            failed_downloads(Err(ErrorType::Java("no build".into())))
                .unwrap()
                .is_some()
        );
        assert!(failed_downloads(Err(ErrorType::NoSource)).is_err());
    }

    #[cfg(any(feature = "neoforge", feature = "forge"))]
    #[test]
    fn a_failed_installer_keeps_the_java_error() {
        let installer = ErrorType::Installer("program not found".into());
        let error = installer_error(installer, Some(ErrorType::Java("no build".into())));
        assert!(matches!(error, ErrorType::Installer(_)), "got: {error}");
        let message = error.to_string();
        assert!(
            message.contains(
                "program not found
no build"
            ),
            "got: {message}"
        );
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
            let err = run_and_collect(command(script), InstallerOutput::Stderr, "installer")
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
        let ok = run_and_collect(command("exit 0"), InstallerOutput::Silent, "installer").await;
        assert!(ok.is_ok());
    }
}
