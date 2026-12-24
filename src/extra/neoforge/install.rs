use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use crate::core::version::install::InstallOptions;
use crate::core::version::{ErrorType, with_path};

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
    Stderr,
    /// Nowhere.
    #[cfg_attr(not(feature = "instances"), allow(dead_code))]
    Silent,
}

pub async fn install(
    version_id: String,
    neoforge_version: String,
    versions_path_option: Option<PathBuf>,
    libs_path_option: Option<PathBuf>,
    assets_path_option: Option<PathBuf>,
) -> Result<(), ErrorType> {
    if !crate::core::safe_name(&version_id) || !crate::core::safe_name(&neoforge_version) {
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
    let base_error = failed_downloads(base)?;

    let (_, _, _, versions_path, libs_path, _) =
        crate::core::version::install::resolve_installation_paths(
            versions_path_option,
            libs_path_option,
            assets_path_option,
        )?;

    let java = installed_java(&versions_path, &version_id).unwrap_or_else(|| "java".into());
    if let Err(e) = install_loader(
        &versions_path,
        &libs_path,
        &version_id,
        &neoforge_version,
        &java,
        MAVEN_URL,
        InstallerOutput::Stderr,
    )
    .await
    {
        return Err(installer_error(e, base_error));
    }
    match base_error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

// Stays `Installer`: a `Java` error means that NeoForge is installed
fn installer_error(error: ErrorType, base_error: Option<ErrorType>) -> ErrorType {
    match (error, base_error) {
        (ErrorType::Installer(message), Some(ErrorType::Java(reason))) => {
            ErrorType::Installer(format!(
                "{message}
{reason}"
            ))
        }
        (error, _) => error,
    }
}

fn failed_downloads(base: Result<(), ErrorType>) -> Result<Option<ErrorType>, ErrorType> {
    match base {
        Ok(()) => Ok(None),
        Err(e @ (ErrorType::Incomplete { .. } | ErrorType::Java(_))) => Ok(Some(e)),
        Err(e) => Err(e),
    }
}

/// The loader part of [`install`]: downloads and runs the installer with `java`.
pub(crate) async fn install_loader(
    versions_path: &Path,
    libs_path: &Path,
    version_id: &str,
    neoforge_version: &str,
    java: &Path,
    maven_url: &str,
    output: InstallerOutput,
) -> Result<(), ErrorType> {
    let _lock = crate::core::dir_lock::shared(&[versions_path, libs_path]).await;
    let parent = versions_path.join("modloaders/neoforge");
    std::fs::create_dir_all(&parent).map_err(with_path(&parent))?;
    let temp_dir = tempfile::tempdir_in(parent)?;
    run_installer(temp_dir.path(), neoforge_version, java, maven_url, output).await?;
    move_installed_files(
        &temp_dir.path().join("fakemc"),
        versions_path,
        libs_path,
        version_id,
        neoforge_version,
    )
}

// NeoForge for 1.20.1 still has the names of Forge
fn is_forge_named(neoforge_version: &str) -> bool {
    neoforge_version.starts_with("1.20.1-47.1.")
}

fn installed_version_id(neoforge_version: &str) -> String {
    if is_forge_named(neoforge_version) {
        neoforge_version.replacen('-', "-forge-", 1)
    } else {
        format!("neoforge-{neoforge_version}")
    }
}

async fn run_installer(
    temp_dir: &Path,
    neoforge_version: &str,
    java: &Path,
    maven_url: &str,
    output: InstallerOutput,
) -> Result<(), ErrorType> {
    let artifact = if is_forge_named(neoforge_version) {
        "forge"
    } else {
        "neoforge"
    };
    let installer_url = format!(
        "{maven_url}/net/neoforged/{artifact}/{neoforge_version}/{artifact}-{neoforge_version}-installer.jar"
    );

    let installer_filename = format!("neoforge-{}-installer.jar", neoforge_version);
    let installer_path = temp_dir.join(&installer_filename);
    crate::core::download::to_file(installer_url, installer_path, None).await?;

    let fakemc_dir = temp_dir.join("fakemc");

    musutils::fs::create_dir_all(&fakemc_dir).map_err(with_path(&fakemc_dir))?;

    let profiles_json_path = fakemc_dir.join("launcher_profiles.json");

    musutils::fs::write(&profiles_json_path, "{}").map_err(with_path(&profiles_json_path))?;

    let mut command = Command::new(java);
    command
        .current_dir(temp_dir)
        .arg("-jar")
        .arg(&installer_filename)
        .arg("--install-client")
        .arg("./fakemc");
    run_and_collect(command, output).await
}

async fn run_and_collect(command: Command, output: InstallerOutput) -> Result<(), ErrorType> {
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

fn move_installed_files(
    fakemc_dir: &Path,
    versions_path: &Path,
    libs_path: &Path,
    version_id: &str,
    neoforge_version: &str,
) -> Result<(), ErrorType> {
    let source_libs = fakemc_dir.join("libraries");
    let target_libs = libs_path.join("modloaders").join("neoforge");

    musutils::fs::create_dir_all(&target_libs).map_err(with_path(&target_libs))?;
    let paths = copy_paths(&source_libs, &target_libs);
    musutils::fs::copy_dir_all(&source_libs, &target_libs).map_err(with_path(&paths))?;

    let installed_id = installed_version_id(neoforge_version);
    let source_version_json = fakemc_dir
        .join("versions")
        .join(&installed_id)
        .join(format!("{installed_id}.json"));

    let target_version_dir = versions_path
        .join("modloaders")
        .join("neoforge")
        .join(version_id)
        .join(neoforge_version);

    musutils::fs::create_dir_all(&target_version_dir).map_err(with_path(&target_version_dir))?;

    let target_version_json = target_version_dir.join(format!("{}.json", neoforge_version));

    let paths = copy_paths(&source_version_json, &target_version_json);
    musutils::fs::copy(&source_version_json, &target_version_json).map_err(with_path(&paths))?;

    Ok(())
}

// A failed copy can be about either side, so the error names both
fn copy_paths(from: &Path, to: &Path) -> PathBuf {
    PathBuf::from(format!("{} -> {}", from.display(), to.display()))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    #[cfg(unix)]
    use super::install_loader;
    use super::{
        InstallerOutput, TAIL_LINES, failed_downloads, installer_error, move_installed_files,
        run_and_collect,
    };
    use crate::core::version::ErrorType;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rmlib_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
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

    #[test]
    fn move_installed_files_copies_libraries_and_version_json() {
        let dir = temp_dir("neoforge_move");
        let fakemc = dir.join("fakemc");
        let version_dir = fakemc.join("versions").join("neoforge-20.4.1");
        fs::create_dir_all(fakemc.join("libraries").join("net")).unwrap();
        fs::write(fakemc.join("libraries").join("net").join("a.jar"), b"jar").unwrap();
        fs::create_dir_all(&version_dir).unwrap();
        fs::write(version_dir.join("neoforge-20.4.1.json"), b"{}").unwrap();

        let versions = dir.join("versions");
        let libs = dir.join("libs");
        move_installed_files(&fakemc, &versions, &libs, "1.20.4", "20.4.1").unwrap();

        let target_libs = libs.join("modloaders").join("neoforge");
        assert!(target_libs.join("net").join("a.jar").is_file());
        let target_version = versions.join("modloaders").join("neoforge").join("1.20.4");
        assert!(target_version.join("20.4.1").join("20.4.1.json").is_file());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn move_installed_files_finds_the_1_20_1_profile() {
        let dir = temp_dir("neoforge_move_1_20_1");
        let fakemc = dir.join("fakemc");
        let version_dir = fakemc.join("versions").join("1.20.1-forge-47.1.106");
        fs::create_dir_all(fakemc.join("libraries")).unwrap();
        fs::create_dir_all(&version_dir).unwrap();
        fs::write(version_dir.join("1.20.1-forge-47.1.106.json"), b"{}").unwrap();

        let versions = dir.join("versions");
        let version = "1.20.1-47.1.106";
        move_installed_files(&fakemc, &versions, &dir.join("libs"), "1.20.1", version).unwrap();

        let target = versions.join("modloaders").join("neoforge").join("1.20.1");
        assert!(
            target
                .join(version)
                .join(format!("{version}.json"))
                .is_file()
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn move_installed_files_without_installer_output_errors() {
        let dir = temp_dir("neoforge_move_missing");
        let err = move_installed_files(
            &dir.join("fakemc"),
            &dir.join("versions"),
            &dir.join("libs"),
            "1.20.4",
            "20.4.1",
        )
        .unwrap_err();
        assert!(matches!(err, ErrorType::Io(_)), "got: {err}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn move_installed_files_copy_error_names_both_paths() {
        let dir = temp_dir("neoforge_move_blocked");
        let source = dir.join("fakemc").join("libraries");
        fs::create_dir_all(source.join("net")).unwrap();
        let target = dir.join("libs").join("modloaders").join("neoforge");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("net"), b"a file instead of a directory").unwrap();

        let err = move_installed_files(
            &dir.join("fakemc"),
            &dir.join("versions"),
            &dir.join("libs"),
            "1.20.4",
            "20.4.1",
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains(&source.display().to_string()), "got: {err}");
        assert!(err.contains(&target.display().to_string()), "got: {err}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    const CHILD: &str = "RMLIB_INSTALLER_CHILD";

    /// Runs in a process of its own, started by the test below.
    #[cfg(unix)]
    #[tokio::test]
    async fn installer_child() {
        use std::os::unix::fs::PermissionsExt;
        let Ok(mode) = std::env::var(CHILD) else {
            return;
        };
        let server = crate::core::download::test_server::Server::start(|_, stream| {
            crate::core::download::test_server::ok(stream, b"installer")
        });
        let dir = tempfile::tempdir().unwrap();
        // Writes what the real installer leaves behind, or fails after a lot of output
        let script = r#"#!/bin/sh
i=0; while [ $i -lt 200 ]; do echo "noise $i"; i=$((i+1)); done
echo "to stderr" >&2
[ -f FAIL ] && exit 3
mkdir -p fakemc/libraries fakemc/versions/neoforge-1.0
echo '{}' > fakemc/versions/neoforge-1.0/neoforge-1.0.json
"#;
        let script = if mode == "fail" {
            script.replace("[ -f FAIL ]", "true")
        } else {
            script.to_string()
        };
        let java = dir.path().join("java");
        fs::write(&java, script).unwrap();
        fs::set_permissions(&java, fs::Permissions::from_mode(0o755)).unwrap();

        let result = install_loader(
            &dir.path().join("versions"),
            &dir.path().join("libs"),
            "1.0",
            "1.0",
            &java,
            &server.url(""),
            InstallerOutput::Silent,
        )
        .await;
        if mode == "fail" {
            let error = result.unwrap_err().to_string();
            assert!(error.contains("exit status: 3"), "{error}");
            assert!(error.contains("noise 199\nto stderr"), "{error}");
            assert!(!error.contains("noise 100\n"), "{error}");
        } else {
            result.unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn captured_installer_output_stays_off_the_terminal() {
        for mode in ["ok", "fail"] {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--nocapture", "--test-threads=1"])
                .arg("extra::neoforge::install::tests::installer_child")
                .env(CHILD, mode)
                .output()
                .unwrap();
            let text = [out.stdout, out.stderr].concat();
            let text = String::from_utf8_lossy(&text);
            assert!(out.status.success(), "{text}");
            assert!(text.contains("1 passed"), "{text}");
            assert!(!text.contains("noise 0"), "{text}");
        }
    }
}
