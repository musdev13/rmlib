use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use crate::core::run::game_handle::spawn_argv;
use crate::core::version::install::InstallOptions;
use crate::core::version::{ErrorType, with_path};

const ERROR_LINES: usize = 10;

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
    let line = "";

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

    let parent = versions_path.join("modloaders/neoforge");
    std::fs::create_dir_all(&parent).map_err(with_path(&parent))?;
    let temp_dir = tempfile::tempdir_in(parent)?;
    let java = installed_java(&versions_path, &version_id).unwrap_or_else(|| "java".into());
    if let Err(e) = run_installer(temp_dir.path(), &neoforge_version, &java, line).await {
        return Err(installer_error(e, base_error));
    }
    move_installed_files(
        &temp_dir.path().join("fakemc"),
        &versions_path,
        &libs_path,
        &version_id,
        &neoforge_version,
    )?;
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

async fn run_installer(
    temp_dir: &Path,
    neoforge_version: &str,
    java: &Path,
    _line: &str,
) -> Result<(), ErrorType> {
    let artifact = if neoforge_version.starts_with("1.20.1-47.1.") {
        "forge"
    } else {
        "neoforge"
    };
    let installer_url = format!(
        "https://maven.neoforged.net/releases/net/neoforged/{artifact}/{neoforge_version}/{artifact}-{neoforge_version}-installer.jar"
    );

    let installer_filename = format!("neoforge-{}-installer.jar", neoforge_version);
    let installer_path = temp_dir.join(&installer_filename);
    musutils::http::download_to(installer_url, &installer_path).await?;

    let fakemc_dir = temp_dir.join("fakemc");

    musutils::fs::create_dir_all(&fakemc_dir).map_err(with_path(&fakemc_dir))?;

    let profiles_json_path = fakemc_dir.join("launcher_profiles.json");

    musutils::fs::write(&profiles_json_path, "{}").map_err(with_path(&profiles_json_path))?;

    let argv = [
        java.to_string_lossy().into_owned(),
        "-jar".to_string(),
        installer_filename,
        "--install-client".to_string(),
        "./fakemc".to_string(),
    ];
    run_and_print(&argv, temp_dir).await
}

// Captured output keeps a console window from opening on Windows
async fn run_and_print(argv: &[String], dir: &Path) -> Result<(), ErrorType> {
    let installer = spawn_argv(argv, dir, true).map_err(ErrorType::Installer)?;
    let mut last_lines = VecDeque::new();
    while let Some(line) = installer.next_line().await {
        eprintln!("{}", line.text);
        if last_lines.len() == ERROR_LINES {
            last_lines.pop_front();
        }
        last_lines.push_back(line.text);
    }
    let status = installer.wait().await.map_err(ErrorType::Installer)?;
    if status.success() {
        return Ok(());
    }
    let mut message = format!("NeoForge installer exited with status: {status}");
    for line in last_lines {
        message.push('\n');
        message.push_str(&line);
    }
    Err(ErrorType::Installer(message))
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

    let source_version_json = fakemc_dir
        .join("versions")
        .join(format!("neoforge-{}", neoforge_version))
        .join(format!("neoforge-{}.json", neoforge_version));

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

    use super::{failed_downloads, installer_error, move_installed_files, run_and_print};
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

    #[tokio::test]
    async fn a_failed_installer_returns_its_last_lines() {
        let dir = std::env::temp_dir();
        let message = async |script: &str| {
            let err = run_and_print(&shell(script), &dir).await.unwrap_err();
            assert!(matches!(err, ErrorType::Installer(_)), "got: {err}");
            err.to_string()
        };
        let lines: String = (1..=12).map(|n| format!("echo line{n}.&& ")).collect();
        let stdout = message(&(lines + "exit 3")).await;
        assert!(stdout.contains("exited with status"), "got: {stdout}");
        assert!(stdout.contains("line12."), "got: {stdout}");
        assert!(!stdout.contains("line1."), "got: {stdout}");
        let stderr = message("echo reason>&2&& exit 3").await;
        assert!(stderr.contains("reason"), "got: {stderr}");
        assert!(run_and_print(&shell("exit 0"), &dir).await.is_ok());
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
}
