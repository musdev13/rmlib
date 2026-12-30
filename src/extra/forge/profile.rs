//! What is inside of an installer. The old one has all in `install_profile.json`. Since
//! 14.23.5.2851 for 1.12.2 the profile is in `version.json` and the files are in `maven/`,
//! since 1.13 there are also steps: programs that make the client out of that of Mojang.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};
use zip::result::ZipError;

use crate::core::download::temp_file;
use crate::core::types::build_maven_path;
use crate::core::version::install::sha1_file;
use crate::core::version::{ErrorType, with_path};

pub(super) type Archive = zip::ZipArchive<File>;

// A small archive can unpack into gigabytes
const MAX_TEXT: u64 = 8 * 1024 * 1024;
const MAX_FILE: u64 = 512 * 1024 * 1024;

#[derive(Debug, Deserialize)]
pub(super) struct Step {
    #[serde(default)]
    sides: Option<Vec<String>>,
    pub jar: String,
    #[serde(default)]
    pub classpath: Vec<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub outputs: BTreeMap<String, String>,
}

#[derive(Debug)]
pub(super) struct Profile {
    pub version: Value,
    /// Its `libraries` are used by the steps, or Forge finds them without the classpath.
    pub tools: Value,
    pub steps: Vec<Step>,
    pub data: BTreeMap<String, String>,
    /// The entry with the JAR of Forge and its path in the libraries, in an old installer.
    jar: Option<(String, String)>,
}

fn broken(what: impl std::fmt::Display) -> ErrorType {
    ErrorType::InvalidData(format!("Forge installer: {what}"))
}

pub(super) fn open(path: &Path) -> Result<Archive, ErrorType> {
    let file = File::open(path).map_err(with_path(path))?;
    zip::ZipArchive::new(file).map_err(broken)
}

pub(super) fn read_text(archive: &mut Archive, name: &str) -> Result<String, ErrorType> {
    let entry = archive.by_name(name);
    let entry = entry.map_err(|e| broken(format!("{name}: {e}")))?;
    let mut bytes = Vec::new();
    entry.take(MAX_TEXT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_TEXT {
        return Err(broken(format!("{name} is over 8 MiB")));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn read_json(archive: &mut Archive, name: &str) -> Result<Value, ErrorType> {
    let text = read_text(archive, name)?;
    serde_json::from_str(&text).map_err(|e| broken(format!("{name}: {e}")))
}

/// `group:artifact:version[:classifier][@extension]` as a path in the libraries.
pub(super) fn maven_path(coordinates: &str) -> Result<String, ErrorType> {
    let (name, extension) = coordinates.split_once('@').unwrap_or((coordinates, "jar"));
    build_maven_path(name, None)
        .map(|path| format!("{}{extension}", path.trim_end_matches("jar")))
        .filter(|path| crate::core::safe_relative(path))
        .ok_or_else(|| broken(format!("invalid file name {coordinates:?}")))
}

impl Profile {
    pub(super) fn read(
        archive: &mut Archive,
        version_id: &str,
        game: &Value,
    ) -> Result<Self, ErrorType> {
        let mut profile = read_json(archive, "install_profile.json")?;
        if !profile.is_object() {
            return Err(broken("install_profile.json is not an object"));
        }
        let mut found = if profile["versionInfo"].is_object() {
            Self::old(profile, game)?
        } else {
            let name = profile["json"].as_str().unwrap_or("/version.json");
            let version = read_json(archive, name.trim_start_matches('/'))?;
            let steps = match profile["processors"].take() {
                Value::Null => Vec::new(),
                steps => serde_json::from_value::<Vec<Step>>(steps).map_err(broken)?,
            };
            let data = profile["data"].as_object().into_iter().flatten();
            Self {
                version,
                tools: json!({"libraries": profile["libraries"].as_array()}),
                steps: steps.into_iter().filter(Step::is_for_client).collect(),
                data: data
                    .filter_map(|(key, value)| {
                        Some((key.clone(), value["client"].as_str()?.to_string()))
                    })
                    .collect(),
                jar: None,
            }
        };
        if !found.version["mainClass"].is_string() || !found.version["libraries"].is_array() {
            return Err(broken("no mainClass or libraries"));
        }
        // 1.6 has its own list of all libraries instead
        found.version["inheritsFrom"] = version_id.into();
        Ok(found)
    }

    fn old(mut profile: Value, game: &Value) -> Result<Self, ErrorType> {
        let mut version = profile["versionInfo"].take();
        let install = &profile["install"];
        let (Some(entry), Some(name)) = (install["filePath"].as_str(), install["path"].as_str())
        else {
            return Err(broken("does not name the JAR of Forge"));
        };
        let names = |json: &Value| -> HashSet<String> {
            let libraries = json["libraries"].as_array().into_iter().flatten();
            let names = libraries.filter_map(|l| l["name"].as_str());
            names.map(str::to_string).collect()
        };
        let of_game = names(game);
        if let Some(libraries) = version["libraries"].as_array_mut() {
            libraries.retain(|l| l["name"].as_str().is_none_or(|n| !of_game.contains(n)));
            for library in libraries {
                // The second one is of the file inside of a `.pack.xz`
                let sha1 = library["checksums"][0].clone();
                if sha1.is_string() {
                    library["sha1"] = sha1;
                }
            }
        }
        Ok(Self {
            version,
            tools: json!({"libraries": []}),
            steps: Vec::new(),
            data: BTreeMap::new(),
            jar: Some((entry.to_string(), maven_path(name)?)),
        })
    }

    pub(super) fn entry(&self, archive: &Archive, path: &str) -> Option<String> {
        let entry = match &self.jar {
            Some((entry, jar)) => (jar == path).then(|| entry.clone())?,
            None => format!("maven/{path}"),
        };
        archive.index_for_name(&entry).is_some().then_some(entry)
    }
}

impl Step {
    fn is_for_client(&self) -> bool {
        let sides = self.sides.as_ref();
        sides.is_none_or(|sides| sides.iter().any(|side| side == "client"))
    }
}

pub(super) fn extract(
    archive: &mut Archive,
    entry: &str,
    to: &Path,
    sha1: Option<&str>,
) -> Result<(), ErrorType> {
    let mut file = archive.by_name(entry).map_err(|e| match e {
        ZipError::Io(e) => ErrorType::Io(e),
        e => broken(format!("{entry}: {e}")),
    })?;
    let dir = to.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(with_path(dir))?;
    let mut temp = temp_file(dir, false).map_err(with_path(dir))?;
    let size = std::io::copy(&mut (&mut file).take(MAX_FILE + 1), temp.as_file_mut())
        .map_err(with_path(to))?;
    if size > MAX_FILE {
        return Err(broken(format!("{entry} is over 512 MiB")));
    }
    if let Some(sha1) = sha1
        && !sha1_file(temp.path())?.eq_ignore_ascii_case(sha1)
    {
        return Err(broken(format!("{entry} is damaged")));
    }
    place(temp.into_temp_path(), to)
}

/// The same file is left alone: a running game may use it.
pub(super) fn place(from: tempfile::TempPath, to: &Path) -> Result<(), ErrorType> {
    if to.is_file() && sha1_file(to).is_ok_and(|old| sha1_file(&from).is_ok_and(|new| new == old)) {
        return Ok(());
    }
    from.persist(to).map_err(|e| with_path(to)(e.error))
}
