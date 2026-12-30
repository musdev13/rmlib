//! A launch from a version JSON and a client JAR given as files.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::core::run::prepare_paths::LaunchPaths;
use crate::core::run::resolve_environment::resolve_environment;
use crate::core::run::{
    LaunchOptions, VersionData, dto::LaunchContext, load_forge_version_data,
    load_quilt_version_data, load_version_data, prepare_paths::paths_with,
    verify_libraries::artifacts,
};

/// The version and the files of a launch, see [`launch_files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchFiles {
    pub version_id: String,
    /// Absolute, for [`LaunchOptions::version_json`].
    pub version_json: Option<String>,
    /// Absolute, for [`LaunchOptions::client_jar`].
    pub client_jar: Option<String>,
}

/// Checks the files given for a launch, makes their paths absolute (the game runs
/// in another directory) and names the version.
///
/// The id is `version_id`, else the `id` of the JSON, else its file name. With a JAR
/// and neither of the other two, the JSON of the same name beside the JAR is used.
pub fn launch_files(
    version_id: Option<&str>,
    version_json: Option<&str>,
    client_jar: Option<&str>,
) -> Result<LaunchFiles, String> {
    let client_jar = client_jar.map(given_jar).transpose()?;
    let mut version_json = version_json
        .map(|path| given_file("version JSON", path))
        .transpose()?;
    if version_id.is_none()
        && version_json.is_none()
        && let Some(jar) = &client_jar
    {
        let beside = jar.with_extension("json");
        if !beside.is_file() {
            return Err(format!(
                "no {} beside the client JAR: add --version-json or a version",
                beside.display()
            ));
        }
        version_json = Some(beside);
    }
    let mut id = version_id.map(str::to_owned);
    if let Some(path) = &version_json {
        let json = read(path)?;
        id = id.or_else(|| {
            json["id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .or_else(|| path.file_stem()?.to_str().map(str::to_owned))
        });
    }
    let version_id = id.ok_or("missing version_id")?;
    if !crate::core::safe_name(&version_id) {
        return Err(format!("invalid version id '{version_id}'"));
    }
    Ok(LaunchFiles {
        version_id,
        version_json: version_json.map(text).transpose()?,
        client_jar: client_jar.map(text).transpose()?,
    })
}

/// How many libraries that a version JSON lists for this system are not in
/// `libs_path`. Those of the versions it inherits from are not counted.
pub fn missing_libraries(version_json: &str, libs_path: &str) -> Result<usize, String> {
    let json = read(&musutils::fs::expand(version_json))?;
    let libs = musutils::fs::expand(libs_path);
    let environment = resolve_environment();
    let context = LaunchContext {
        my_os: environment.my_os,
        my_arch: environment.my_arch,
        placeholders: Default::default(),
    };
    let listed =
        artifacts(&json, &context).map_err(|e| format!("invalid library metadata: {e}"))?;
    Ok(listed
        .iter()
        .filter(|library| !libs.join(&library.path).is_file())
        .count())
}

/// The paths and version data of a launch, with the files of `opts` in place of
/// the installed ones.
pub(super) fn load_launch(
    opts: &LaunchOptions,
    logs: bool,
) -> Result<(LaunchPaths, VersionData), String> {
    if opts.client_jar.is_some() && opts.neoforge_version.is_some() {
        return Err(NEOFORGE_JAR.into());
    }
    let forge_client = opts.forge_version.is_some() && forge_makes_client(&opts.version_id);
    if opts.client_jar.is_some() && forge_client {
        return Err(FORGE_JAR.into());
    }
    let version_json = opts
        .version_json
        .as_deref()
        .map(|path| given_file("version JSON", path))
        .transpose()?;
    let mut client_jar = opts.client_jar.as_deref().map(given_jar).transpose()?;
    // NeoForge and newer Forge do not take the game from this JAR
    if client_jar.is_none()
        && opts.neoforge_version.is_none()
        && !forge_client
        && let Some(path) = &version_json
    {
        let beside = path.with_extension("jar");
        if beside.is_file() {
            client_jar = Some(given_jar(&text(beside)?)?);
        }
    }

    let mut paths = paths_with(
        &opts.version_id,
        &opts.versions_path,
        &opts.assets_path,
        &opts.libs_path,
        &opts.native_path,
        &opts.game_path,
        version_json,
    )?;
    let version_data = match (
        &opts.fabric_version,
        &opts.quilt_version,
        &opts.neoforge_version,
        &opts.forge_version,
    ) {
        (None, Some(quilt), ..) => load_quilt_version_data(&opts.version_id, quilt, &paths, logs)?,
        (None, None, None, Some(forge)) => {
            load_forge_version_data(&opts.version_id, forge, &paths, logs)?
        }
        (fabric, ..) => load_version_data(
            &opts.version_id,
            fabric.as_deref(),
            opts.neoforge_version.as_deref(),
            &paths,
            logs,
        )?,
    };

    if !paths.client_jar.is_file()
        && let Some(id) = version_data.version_json["jar"].as_str()
    {
        if !crate::core::safe_name(id) {
            return Err("invalid jar id".into());
        }
        paths.client_jar = paths.versions.join(id).join(format!("{id}.jar"));
        if opts.native_path.is_empty() {
            paths.native = paths.libs.join("natives").join(id)
        }
    }
    // Last: the natives stay those of the version
    if let Some(jar) = client_jar {
        paths.client_jar = jar;
    }
    Ok((paths, version_data))
}

/// A version JSON given directly, with what it inherits.
#[cfg(feature = "instances")]
pub(crate) fn given_version(
    version_id: &str,
    versions_path: &Path,
    version_json: &str,
) -> Result<Value, String> {
    let versions = versions_path.to_string_lossy();
    let paths = paths_with(
        version_id,
        &versions,
        "",
        "",
        "",
        "",
        Some(version_json.into()),
    )?;
    Ok(load_version_data(version_id, None, None, &paths, true)?.version_json)
}

pub(crate) const NEOFORGE_JAR: &str =
    "a client JAR cannot be given with NeoForge: NeoForge does not take the game from it";

pub(crate) const FORGE_JAR: &str = "a client JAR cannot be given with Forge for Minecraft 1.13 and newer: Forge does not take the game from it";

/// Since 1.13 Forge comes with a client of its own, before that it changes the given one.
pub(crate) fn forge_makes_client(version_id: &str) -> bool {
    let minor = version_id.strip_prefix("1.").and_then(|rest| {
        rest.split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()
    });
    minor.is_none_or(|minor: u32| minor >= 13)
}

fn given_file(what: &str, path: &str) -> Result<PathBuf, String> {
    let path = musutils::fs::expand(path);
    let path = std::path::absolute(&path)
        .map_err(|e| format!("invalid {what} path '{}': {e}", path.display()))?;
    match std::fs::metadata(&path) {
        Ok(found) if found.is_file() => Ok(path),
        Ok(_) => Err(format!("{what} is not a file: {}", path.display())),
        Err(e) => Err(format!("cannot read {what} {}: {e}", path.display())),
    }
}

fn given_jar(path: &str) -> Result<PathBuf, String> {
    let path = given_file("client JAR", path)?;
    let separator = if cfg!(windows) { ';' } else { ':' };
    if path.to_string_lossy().contains(separator) {
        return Err(format!(
            "client JAR cannot be on the Java classpath, its path has '{separator}': {}",
            path.display()
        ));
    }
    Ok(path)
}

fn text(path: PathBuf) -> Result<String, String> {
    path.into_os_string()
        .into_string()
        .map_err(|path| format!("path is not UTF-8: {}", Path::new(&path).display()))
}

fn read(path: &Path) -> Result<Value, String> {
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&data).map_err(|e| format!("{}: {e}", path.display()))
}
