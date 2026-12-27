//! Servers with a jar of the user's own, which is never downloaded or touched: for
//! versions Mojang has no server file of, and for cores rmlib does not know.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::core::{CoreChoice, is_build};
use super::error::ServerError;
use super::properties::Properties;
use super::store::{CONFIG_FILE, PROPERTIES_FILE, Server, ServerConfig, Servers, write_new};
use crate::extra::dir_name::problem;

/// A `version.json` of a server is a few hundred bytes.
const VERSION_LIMIT: u64 = 64 * 1024;

/// A directory that [`Servers::adopt`] can turn into a server.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct FoundServer {
    pub name: String,
    pub dir: PathBuf,
    /// The names of the jars in it, sorted.
    pub jars: Vec<String>,
    /// The Minecraft version it seems to be of, see [`guess_version`].
    pub version: Option<String>,
}

/// Whether `name` can be the jar of a server: a file in its directory that Java does
/// not take for an option or a file of arguments.
pub(super) fn is_jar_name(name: &str) -> bool {
    let end = name.len().checked_sub(4).and_then(|at| name.get(at..));
    end.is_some_and(|end| end.eq_ignore_ascii_case(".jar"))
        && crate::core::safe_name(name)
        && !name.contains("..")
        && !name.starts_with(['-', '.', '@'])
        && !name.contains(char::is_control)
}

pub(super) fn open_zip(path: &Path) -> Result<zip::ZipArchive<File>, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    zip::ZipArchive::new(file).map_err(|e| e.to_string())
}

/// That the jar of a server is there and whole enough to be read.
pub(super) fn check_jar(server: &Path, name: &str) -> Result<(), ServerError> {
    let path = server.join(name);
    let wrong = |reason: String| {
        ServerError::InvalidSettings(format!("the server jar {}: {reason}", path.display()))
    };
    if !path.is_file() {
        return Err(wrong("there is no such file".into()));
    }
    open_zip(&path).map(drop).map_err(wrong)
}

/// The Minecraft version of a server jar, from its `version.json` or its name.
/// `None` if neither tells.
pub fn guess_version(jar: &Path) -> Option<String> {
    version_inside(jar).or_else(|| {
        let name = jar.file_stem()?.to_str()?;
        version_of_name(name)
    })
}

fn version_inside(jar: &Path) -> Option<String> {
    let mut zip = open_zip(jar).ok()?;
    let mut bytes = Vec::new();
    let entry = zip.by_name("version.json").ok()?;
    entry.take(VERSION_LIMIT).read_to_end(&mut bytes).ok()?;
    let json: Value = serde_json::from_slice(&bytes).ok()?;
    let id = json["id"].as_str()?;
    is_build(id).then(|| id.to_string())
}

/// The version that a name such as `beta 1.7.3` or `paper-1.21.1-133` holds, as
/// Mojang names it.
fn version_of_name(name: &str) -> Option<String> {
    let name = name.to_ascii_lowercase();
    let bytes = name.as_bytes();
    let word = |at: usize| bytes[at].is_ascii_alphanumeric();
    for start in 0..bytes.len() {
        if !bytes[start].is_ascii_digit() {
            continue;
        }
        let before = start.checked_sub(1).map(|at| bytes[at]);
        // `b1.7.3`; in `r1.0` and the like the number is of something else
        let letter = before.filter(|c| matches!(c, b'a' | b'b') && (start < 2 || !word(start - 2)));
        if letter.is_none() && before.is_some_and(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        // Inside a number
        if start >= 2 && bytes[start - 1] == b'.' && bytes[start - 2].is_ascii_digit() {
            continue;
        }
        let end = name[start..]
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .map_or(name.len(), |at| start + at);
        let number = name[start..end].trim_end_matches('.');
        let parts: Vec<&str> = number.split('.').collect();
        if !(2..=3).contains(&parts.len()) || parts.iter().any(|part| part.is_empty()) {
            continue;
        }
        let head = name[..start].trim_end_matches([' ', '-', '_', '.']);
        let age = match letter {
            Some(letter) => Some(char::from(letter)),
            None if head.ends_with("beta") => Some('b'),
            None if head.ends_with("alpha") => Some('a'),
            None => None,
        };
        match age {
            Some(age) if matches!(parts[0], "0" | "1") => {
                // As in `a1.2.3_04`
                let update = name[end..].strip_prefix('_').and_then(|rest| {
                    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
                    (digits == 2).then(|| &rest[..2])
                });
                let update = update.map(|u| format!("_{u}")).unwrap_or_default();
                return Some(format!("{age}{number}{update}"));
            }
            // Releases are 1.x, and since 2026 named after the year
            None if parts[0] == "1" || parts[0].parse::<u32>().is_ok_and(|n| n >= 25) => {
                return Some(number.to_string());
            }
            _ => {}
        }
    }
    None
}

/// The jars at the top of a directory, sorted.
fn jars(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut jars: Vec<String> = entries
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_jar_name(name))
        .collect();
    jars.sort();
    jars
}

impl Servers {
    /// Creates the server `name` with a copy of the jar at `jar`, which keeps its
    /// name. [`Servers::install`] then gets Java.
    pub fn create_custom(
        &self,
        name: &str,
        config: &ServerConfig,
        properties: &Properties,
        jar: impl AsRef<Path>,
    ) -> Result<Server, ServerError> {
        let source = jar.as_ref();
        let file = source.file_name().and_then(|file| file.to_str());
        let choice = CoreChoice::custom(file.unwrap_or_default());
        config.check()?;
        choice.check()?;
        properties.port()?;
        self.check_free(name)?;
        let staging = self.staging()?;
        let target = staging.path().join(file.unwrap_or_default());
        std::fs::copy(source, &target).map_err(ServerError::io(source))?;
        write_new(staging.path(), config, &choice)?;
        properties.write(&staging.path().join(PROPERTIES_FILE))?;
        self.commit(staging, name)
    }

    /// The directories that are no servers yet but hold a jar, sorted by name.
    pub fn found(&self) -> Result<Vec<FoundServer>, ServerError> {
        let entries = match std::fs::read_dir(self.root()) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(ServerError::io(self.root())(e)),
        };
        let mut found: Vec<FoundServer> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let dir = entry.path();
                // Names that start with a dot, as of staging directories, are invalid
                if problem(&name).is_some() || dir.join(CONFIG_FILE).symlink_metadata().is_ok() {
                    return None;
                }
                let jars = jars(&dir);
                if jars.is_empty() {
                    return None;
                }
                let version = jars
                    .iter()
                    .find_map(|jar| guess_version(&dir.join(jar)))
                    .or_else(|| version_of_name(&name));
                Some(FoundServer {
                    name,
                    dir,
                    jars,
                    version,
                })
            })
            .collect();
        found.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(found)
    }

    /// Turns a directory that has `jar` into a server where it is. Only adds
    /// `rml-server.json`, and `server.properties` if there is none.
    pub fn adopt(
        &self,
        name: &str,
        config: &ServerConfig,
        jar: &str,
    ) -> Result<Server, ServerError> {
        let dir = self.dir(name)?;
        if !dir.is_dir() {
            return Err(ServerError::NotFound(name.to_string()));
        }
        if dir.join(CONFIG_FILE).symlink_metadata().is_ok() {
            return Err(ServerError::AlreadyExists(name.to_string()));
        }
        config.check()?;
        let choice = CoreChoice::custom(jar);
        choice.check()?;
        if !dir.join(jar).is_file() {
            return Err(ServerError::InvalidSettings(format!(
                "there is no {jar} in {}",
                dir.display()
            )));
        }
        let properties = dir.join(PROPERTIES_FILE);
        let new = properties.symlink_metadata().is_err();
        if new {
            Properties::new_server().write(&properties)?;
        }
        if let Err(e) = write_new(&dir, config, &choice) {
            if new {
                let _ = std::fs::remove_file(&properties);
            }
            return Err(e);
        }
        self.get(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_jars() {
        for good in ["a.jar", "Craft Bukkit-1.7.JAR", "сервер.jar", "server.jar"] {
            assert!(is_jar_name(good), "{good}");
        }
        for bad in [
            "", ".jar", ".a.jar", "-a.jar", "@a.jar", "a/b.jar", "a\\b.jar", "../a.jar", "a..jar",
            "c:a.jar", "a.jar ", "a.zip", "a\n.jar", "jar",
        ] {
            assert!(!is_jar_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn versions_are_guessed_from_names() {
        for (name, version) in [
            ("beta 1.7.3", Some("b1.7.3")),
            ("beta-1.7.3", Some("b1.7.3")),
            ("Beta_1.7.3", Some("b1.7.3")),
            ("b1.7.3", Some("b1.7.3")),
            ("alpha 1.2.6", Some("a1.2.6")),
            ("a1.2.6", Some("a1.2.6")),
            ("a1.2.3_04", Some("a1.2.3_04")),
            ("minecraft_server.1.5.2", Some("1.5.2")),
            ("craftbukkit-1.5.2-R1.0", Some("1.5.2")),
            ("paper-1.21.1-133", Some("1.21.1")),
            ("1.0", Some("1.0")),
            ("spigot-26.1", Some("26.1")),
            ("craftbukkit-1060", None),
            ("craftbukkit-R1.0", None),
            ("jdk-21.0.1", None),
            ("server", None),
            ("24w14a", None),
            ("1.2.3.4", None),
        ] {
            assert_eq!(version_of_name(name).as_deref(), version, "{name}");
        }
    }
}
