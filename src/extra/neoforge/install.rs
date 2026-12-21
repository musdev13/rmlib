use std::path::{Path, PathBuf};
use std::process::Command;

use crate::core::version::install::InstallOptions;
use crate::core::version::{ErrorType, with_path};

pub async fn install(
    version_id: String,
    neoforge_version: String,
    versions_path_option: Option<PathBuf>,
    libs_path_option: Option<PathBuf>,
    assets_path_option: Option<PathBuf>,
) -> Result<(), ErrorType> {
    let line = musutils::types::line::draw_colored('=', 35, musutils::color::Colors::Yellow);

    println!(
        "{}: soft installing base version for NeoForge...",
        musutils::types::Status::Task.as_colored_str()
    );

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
    if !matches!(
        base,
        Ok(()) | Err(ErrorType::Incomplete { .. }) | Err(ErrorType::Java(_))
    ) {
        return base;
    }

    println!("{}", line.clone());
    println!(
        "{}: base version for NeoForge successfully soft-installed!",
        musutils::types::Status::Ok.as_colored_str()
    );
    println!("{}", line.clone());

    let (_, _, _, versions_path, libs_path, _) =
        crate::core::version::install::resolve_installation_paths(
            versions_path_option,
            libs_path_option,
            assets_path_option,
        )?;

    println!("{}", line.clone());

    let temp_dir = versions_path
        .join("modloaders")
        .join("neoforge")
        .join("temp");

    println!(
        "{}: creating NeoForge temp directory...",
        musutils::types::Status::Task.as_colored_str()
    );
    musutils::fs::create_dir_all(&temp_dir).map_err(with_path(&temp_dir))?;
    println!(
        "{}: temp directory created!",
        musutils::types::Status::Ok.as_colored_str()
    );

    println!("{}", line.clone());

    // The installer needs the Java of the base version, which the base install has set up
    let java = installed_java(&versions_path, &version_id).unwrap_or_else(|| PathBuf::from("java"));
    let result = match run_installer(&temp_dir, &neoforge_version, &java, &line).await {
        Ok(()) => move_installed_files(
            &temp_dir.join("fakemc"),
            &versions_path,
            &libs_path,
            &version_id,
            &neoforge_version,
        ),
        Err(e) => Err(e),
    };

    println!(
        "{}: cleaning up temp directory...",
        musutils::types::Status::Task.as_colored_str()
    );
    let _ = musutils::fs::remove_dir_all(&temp_dir);
    result?;

    println!("{}", line.clone());
    println!(
        "{}: NeoForge installation completed successfully!",
        musutils::types::Status::Ok.as_colored_str()
    );
    println!("{}", line.clone());

    base
}

async fn run_installer(
    temp_dir: &Path,
    neoforge_version: &str,
    java: &Path,
    line: &str,
) -> Result<(), ErrorType> {
    let installer_url = format!(
        "https://maven.neoforged.net/releases/net/neoforged/neoforge/{}/neoforge-{}-installer.jar",
        neoforge_version, neoforge_version
    );

    println!(
        "{}: downloading NeoForge installer for `{}`...",
        musutils::types::Status::Task.as_colored_str(),
        neoforge_version
    );

    let installer_bytes = musutils::http::get_file(installer_url).await?;

    let installer_filename = format!("neoforge-{}-installer.jar", neoforge_version);
    let installer_path = temp_dir.join(&installer_filename);
    musutils::fs::write(&installer_path, installer_bytes).map_err(with_path(&installer_path))?;

    println!(
        "{}: NeoForge installer downloaded successfully!",
        musutils::types::Status::Ok.as_colored_str()
    );

    println!("{}", line);

    println!(
        "{}: preparing fakemc folder...",
        musutils::types::Status::Task.as_colored_str()
    );

    let fakemc_dir = temp_dir.join("fakemc");

    println!(
        "{}: creating fakemc directory...",
        musutils::types::Status::Inf.as_colored_str()
    );
    musutils::fs::create_dir_all(&fakemc_dir).map_err(with_path(&fakemc_dir))?;

    let profiles_json_path = fakemc_dir.join("launcher_profiles.json");

    println!(
        "{}: creating launcher profile json...",
        musutils::types::Status::Inf.as_colored_str()
    );
    musutils::fs::write(&profiles_json_path, "{}").map_err(with_path(&profiles_json_path))?;

    println!(
        "{}: fakemc folder prepared successfully!",
        musutils::types::Status::Ok.as_colored_str()
    );

    println!("{}", line);

    println!(
        "{}: running NeoForge installer...",
        musutils::types::Status::Task.as_colored_str()
    );

    let status = Command::new(java)
        .current_dir(temp_dir)
        .arg("-jar")
        .arg(&installer_filename)
        .arg("--install-client")
        .arg("./fakemc")
        .status()
        .map_err(|e| ErrorType::Installer(format!("failed to execute java process: {e}")))?;

    if !status.success() {
        return Err(ErrorType::Installer(format!(
            "NeoForge installer exited with status: {status}"
        )));
    }

    println!(
        "{}: NeoForge installer executed successfully!",
        musutils::types::Status::Ok.as_colored_str()
    );

    println!("{}", line);

    Ok(())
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
    println!(
        "{}: moving libraries to destination...",
        musutils::types::Status::Task.as_colored_str()
    );
    let source_libs = fakemc_dir.join("libraries");
    let target_libs = libs_path.join("modloaders").join("neoforge");

    musutils::fs::create_dir_all(&target_libs).map_err(with_path(&target_libs))?;
    let paths = copy_paths(&source_libs, &target_libs);
    musutils::fs::copy_dir_all(&source_libs, &target_libs).map_err(with_path(&paths))?;

    println!(
        "{}: moving version json...",
        musutils::types::Status::Task.as_colored_str()
    );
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

    use super::move_installed_files;
    use crate::core::version::ErrorType;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rmlib_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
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
