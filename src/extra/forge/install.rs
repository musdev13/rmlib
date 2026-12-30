use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use musutils::http::HttpError;
use serde_json::{Value, json};

use super::fetch_list::releases;
use super::profile::{Profile, extract, maven_path, open};
use super::steps::Work;
use crate::core::run::{dto::LaunchContext, resolve_environment, verify_libraries::artifacts};
use crate::core::version::install::{cached, download_loader_libraries};
use crate::core::version::{ErrorType, with_path};
use crate::extra::forge_meta::{MAVEN_URL, check_supported, installer_url, numbers};
use crate::extra::installer::{Game, InstallerOutput};

/// Not a key of Mojang: the files that Forge finds without the classpath.
const FILES: &str = "files";
/// The installers up to this version have wrong hashes of what their steps make.
const WRONG_HASHES: [u32; 3] = [28, 1, 15];

pub async fn install(
    version_id: String,
    forge_version: String,
    versions_path_option: Option<PathBuf>,
    libs_path_option: Option<PathBuf>,
    assets_path_option: Option<PathBuf>,
) -> Result<(), ErrorType> {
    if !crate::core::safe_name(&version_id) || !crate::core::safe_name(&forge_version) {
        return Err(ErrorType::InvalidData("invalid version identifier".into()));
    }
    check_supported(&version_id)?;
    let game = Game::install(
        &version_id,
        versions_path_option,
        libs_path_option,
        assets_path_option,
    )
    .await?;
    let loader = install_loader(
        &game.versions_path,
        &game.libs_path,
        &version_id,
        &forge_version,
        &game.java,
        MAVEN_URL,
        InstallerOutput::Stderr,
    )
    .await;
    game.finish(loader)
}

/// The loader part of [`install`]. Writes the profile last: without it Forge is not installed.
pub(crate) async fn install_loader(
    versions_path: &Path,
    libs_path: &Path,
    version_id: &str,
    forge_version: &str,
    java: &Path,
    maven_url: &str,
    output: InstallerOutput,
) -> Result<(), ErrorType> {
    check_supported(version_id)?;
    let _lock = crate::core::dir_lock::shared(&[versions_path, libs_path]).await;
    let parent = versions_path.join("modloaders/forge");
    let libs = libs_path.join("modloaders/forge");
    let profile_path = parent
        .join(version_id)
        .join(format!("{forge_version}.json"));
    if let Some(json) = read_json(&profile_path)
        && damaged(&json, &libs).await?.is_none()
    {
        return Ok(());
    }

    let releases = releases(maven_url, version_id).await?;
    let Some(release) = releases.iter().find(|r| r.version == forge_version) else {
        return Err(ErrorType::InvalidData(format!(
            "there is no Forge {forge_version} for Minecraft {version_id}"
        )));
    };
    std::fs::create_dir_all(&parent).map_err(with_path(&parent))?;
    let temp_dir = tempfile::tempdir_in(&parent).map_err(with_path(&parent))?;
    let installer = format!("forge-{}-installer.jar", release.full);
    let installer_path = temp_dir.path().join(&installer);
    download(&installer_url(maven_url, &release.full), &installer_path)
        .await
        .map_err(|e| match e {
            ErrorType::Http(HttpError::Status(404)) => ErrorType::InvalidData(format!(
                "Forge {forge_version} for Minecraft {version_id} has no installer"
            )),
            e => e,
        })?;

    let game_dir = versions_path.join(version_id);
    let game = read_json(&game_dir.join(format!("{version_id}.json"))).unwrap_or_default();
    let mut archive = open(&installer_path)?;
    let mut profile = Profile::read(&mut archive, version_id, &game)?;
    let mut remote = Vec::new();
    for json in [&profile.version, &profile.tools] {
        for library in artifacts(json, &context())? {
            let path = libs.join(&library.path);
            let sha1 = library.sha1.as_deref();
            if let Some(entry) = profile.entry(&archive, &library.path)
                && (sha1.is_none() || !cached(&path, sha1).await)
            {
                extract(&mut archive, &entry, &path, sha1)?;
            }
        }
        let libraries = json["libraries"].as_array().into_iter().flatten();
        // Without an address: from the archive, or made by a step
        remote.extend(
            libraries
                .filter(|library| library["downloads"]["artifact"]["url"] != "")
                .cloned(),
        );
    }
    download_loader_libraries(&json!({"libraries": remote}), &libs).await?;

    let mut files = found_by_forge(&profile)?;
    if !profile.steps.is_empty() {
        let work = Work {
            dir: temp_dir.path(),
            installer: &installer,
            version_id,
            game_jar: &game_dir.join(format!("{version_id}.jar")),
            libs: &libs,
            java,
            check_hashes: numbers(forge_version)[..] > WRONG_HASHES[..],
            output,
        };
        let made = work.run(&profile, &mut archive).await?;
        for file in made.keys() {
            work.keep(file)?;
        }
        files.extend(made);
    }
    let files = files.into_iter().map(|(path, sha1)| match sha1 {
        Some(sha1) => json!({"path": path, "sha1": sha1}),
        None => json!({"path": path}),
    });
    profile.version[FILES] = files.collect();
    if let Some(file) = damaged(&profile.version, &libs).await? {
        return Err(ErrorType::Installer(format!(
            "{} is missing or damaged",
            file.display()
        )));
    }

    let dir = parent.join(version_id);
    std::fs::create_dir_all(&dir).map_err(with_path(&dir))?;
    let text = serde_json::to_string_pretty(&profile.version)?;
    musutils::fs::write_atomic(&profile_path, text).map_err(with_path(&profile_path))
}

fn context() -> LaunchContext {
    let env = resolve_environment();
    LaunchContext {
        my_os: env.my_os,
        my_arch: env.my_arch,
        placeholders: Default::default(),
    }
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

async fn download(url: &str, path: &Path) -> Result<(), ErrorType> {
    let sha1 = match musutils::http::get_file(format!("{url}.sha1")).await {
        Ok(text) => Some(String::from_utf8_lossy(&text).trim().to_string()),
        Err(HttpError::Status(404)) => None,
        Err(e) => return Err(e.into()),
    };
    crate::core::download::to_file(url.to_string(), path.to_path_buf(), sha1).await?;
    Ok(())
}

/// Libraries of the installer that no step uses: Forge looks for them itself.
fn found_by_forge(profile: &Profile) -> Result<BTreeMap<String, Option<String>>, ErrorType> {
    let mut used = HashSet::new();
    for step in &profile.steps {
        let files = step.args.iter().filter_map(|arg| {
            let name = arg.strip_prefix('[')?.strip_suffix(']')?;
            Some(name.to_string())
        });
        let programs = std::iter::once(&step.jar).chain(&step.classpath).cloned();
        for name in programs.chain(files) {
            used.insert(maven_path(&name)?);
        }
    }
    let listed = artifacts(&profile.version, &context())?;
    used.extend(listed.into_iter().map(|library| library.path));
    let tools = artifacts(&profile.tools, &context())?.into_iter();
    Ok(tools
        .filter(|library| !used.contains(&library.path))
        .map(|library| (library.path, library.sha1))
        .collect())
}

async fn damaged(json: &Value, libs: &Path) -> Result<Option<PathBuf>, ErrorType> {
    let mut files: Vec<(String, Option<String>)> = artifacts(json, &context())?
        .into_iter()
        .map(|library| (library.path, library.sha1))
        .collect();
    files.extend(json[FILES].as_array().into_iter().flatten().map(|file| {
        let text = |key: &str| file[key].as_str().map(str::to_string);
        (text("path").unwrap_or_default(), text("sha1"))
    }));
    for (path, sha1) in files {
        let path = libs.join(path);
        if !cached(&path, sha1.as_deref()).await {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

#[cfg(feature = "instances")]
pub(crate) fn lacks_files(json: &Value, libs: &Path) -> bool {
    let mut files = json[FILES].as_array().into_iter().flatten();
    files.any(|file| {
        file["path"]
            .as_str()
            .is_none_or(|path| !libs.join(path).is_file())
    })
}
