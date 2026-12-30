//! Log4Shell: with the Log4j of 1.7 to 1.18.1 a chat message can run a program.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::core::run::VersionData;
use crate::core::types::build_maven_path;

/// A file of Mojang for servers. Those for clients are not used: their console
/// output is XML.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LogConfig {
    pub url: &'static str,
    pub sha1: &'static str,
}

/// For Log4j before 2.7: drops the messages with `${`.
pub(crate) const FILTERING: LogConfig = LogConfig {
    url: "https://launcher.mojang.com/v1/objects/4bb89a97a66f350bc9f73b3ca8509632682aea2e/log4j2_17-111.xml",
    sha1: "4bb89a97a66f350bc9f73b3ca8509632682aea2e",
};

/// For 2.7 and newer: writes the messages as they are.
pub(crate) const LITERAL: LogConfig = LogConfig {
    url: "https://launcher.mojang.com/v1/objects/02937d122c86ce73319ef9975b58896fc1b491d1/log4j2_112-116.xml",
    sha1: "02937d122c86ce73319ef9975b58896fc1b491d1",
};

/// For 2.10 and newer.
pub(crate) const NO_LOOKUPS: &str = "-Dlog4j2.formatMsgNoLookups=true";

impl LogConfig {
    pub(crate) fn path(&self, assets: &Path) -> PathBuf {
        let name = self.url.rsplit('/').next().unwrap_or_default();
        assets.join("log_configs").join(name)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Protection {
    File(&'static LogConfig),
    Property,
}

fn log4j_minor(library: &Value) -> Option<u32> {
    let version = library["name"]
        .as_str()?
        .strip_prefix("org.apache.logging.log4j:log4j-core:2.")?;
    let digits = version.find(|c: char| !c.is_ascii_digit());
    version[..digits.unwrap_or(version.len())].parse().ok()
}

fn is_there(library: &Value, libs: &Path) -> bool {
    let path = library["downloads"]["artifact"]["path"].as_str();
    let path = path
        .map(str::to_string)
        .or_else(|| build_maven_path(library["name"].as_str()?, None));
    path.is_some_and(|path| libs.join(path).is_file())
}

/// Log4j takes a comma for a list of files, and Java 8 loses letters outside of the
/// encoding of Windows.
fn is_plain(path: &Path) -> bool {
    let path = path.to_string_lossy();
    path.chars().all(|c| c.is_ascii() && !",#%?".contains(c))
}

/// Not for every path: `%20` means something else in a `.bat` file.
fn address(path: &Path) -> String {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = String::from("file://");
    for (at, byte) in path.as_os_str().as_encoded_bytes().iter().enumerate() {
        let byte = if cfg!(windows) && *byte == b'\\' {
            b'/'
        } else {
            *byte
        };
        if at == 0 && byte != b'/' {
            out.push('/');
        }
        match byte {
            b'/' | b':' | b'-' | b'.' | b'_' | b'~' => out.push(byte.into()),
            _ if byte.is_ascii_alphanumeric() => out.push(byte.into()),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

impl Protection {
    /// By the Log4j in the classpath: the first one that is in `libs`, as the list keeps
    /// that of a parent version too. Without files, by the oldest one.
    pub(crate) fn of(version_json: &Value, libs: Option<&Path>) -> Option<Self> {
        let mut oldest: Option<u32> = None;
        for library in version_json["libraries"].as_array()? {
            let Some(minor) = log4j_minor(library) else {
                continue;
            };
            if libs.is_some_and(|libs| is_there(library, libs)) {
                oldest = Some(minor);
                break;
            }
            oldest = Some(oldest.map_or(minor, |oldest| oldest.min(minor)));
        }
        match oldest? {
            0..=6 => Some(Self::File(&FILTERING)),
            7..=9 => Some(Self::File(&LITERAL)),
            10..=14 => Some(Self::Property),
            _ => None,
        }
    }

    /// The Log4j of a loader comes before that of the game in the classpath.
    pub(crate) fn of_launch(version: &VersionData, libs: &Path) -> Option<Self> {
        let loader = version.modloader_json.as_ref().filter(|json| {
            let mut libraries = json["libraries"].as_array().into_iter().flatten();
            libraries.any(|l| log4j_minor(l).is_some() && is_there(l, &version.loader_libs_path))
        });
        match loader {
            Some(json) => Self::of(json, Some(&version.loader_libs_path)),
            None => Self::of(&version.version_json, Some(libs)),
        }
    }

    pub(crate) fn argument(&self, assets: &Path) -> String {
        match self {
            Self::File(config) => {
                let path = config.path(assets);
                let value = match is_plain(&path) {
                    true => path.display().to_string(),
                    false => address(&path),
                };
                format!("-Dlog4j.configurationFile={value}")
            }
            Self::Property => NO_LOOKUPS.to_string(),
        }
    }
}

pub(crate) fn log_config(version_json: &Value, libs: Option<&Path>) -> Option<&'static LogConfig> {
    match Protection::of(version_json, libs)? {
        Protection::File(config) => Some(config),
        Protection::Property => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn protection_by_the_log4j_of_the_version() {
        let file = Protection::File;
        for (listed, expected) in [
            (vec![], None),                               // 1.6.4
            (vec!["2.0-beta9"], Some(file(&FILTERING))),  // 1.7 to 1.11.2
            (vec!["2.8.1"], Some(file(&LITERAL))),        // 1.12 to 1.16.5
            (vec!["2.14.1"], Some(Protection::Property)), // 1.17 to 1.18.1
            (vec!["2.17.0"], None),                       // 1.18.2
            (vec!["2.24.1"], None),
            (vec!["2.15.0", "2.8.1"], Some(file(&LITERAL))), // Forge for 1.12.2
            (vec!["1.2.17"], None),
        ] {
            let mut libraries = vec![json!({"name": "org.apache.logging.log4j:log4j-api:2.8.1"})];
            libraries.extend(listed.iter().map(
                |version| json!({"name": format!("org.apache.logging.log4j:log4j-core:{version}")}),
            ));
            let version = json!({"libraries": libraries});
            assert_eq!(Protection::of(&version, None), expected, "{listed:?}");
        }
        assert_eq!(Protection::of(&json!({}), None), None);
    }

    #[test]
    fn odd_paths_are_passed_as_addresses() {
        let root = Path::new(if cfg!(windows) { "C:/" } else { "/" });
        let argument = |dir: &str| Protection::File(&LITERAL).argument(&root.join(dir));
        let name = "log_configs/log4j2_112-116.xml";
        let start = if cfg!(windows) {
            "file:///C:"
        } else {
            "file://"
        };
        for (dir, encoded) in [
            ("a,b", "a%2Cb"),
            ("\u{e9} \u{65e5}", "%C3%A9%20%E6%97%A5"),
            ("a, b+100%25 #1", "a%2C%20b%2B100%2525%20%231"),
        ] {
            let expected = format!("-Dlog4j.configurationFile={start}/{encoded}/{name}");
            assert_eq!(argument(dir), expected);
        }
        let plain = LITERAL.path(&root.join("two words"));
        let expected = format!("-Dlog4j.configurationFile={}", plain.display());
        assert_eq!(argument("two words"), expected);
        let old = Protection::File(&FILTERING).argument(&root.join("a,b"));
        assert!(
            old.ends_with("/a%2Cb/log_configs/log4j2_17-111.xml"),
            "{old}"
        );
    }

    #[test]
    fn the_log4j_in_the_classpath_counts() {
        let temp = tempfile::tempdir().unwrap();
        let version = json!({"libraries": [
            {"name": "org.apache.logging.log4j:log4j-core:2.15.0"},
            {"name": "org.apache.logging.log4j:log4j-core:2.8.1",
             "downloads": {"artifact": {"path": "old.jar"}}},
        ]});
        let of = || Protection::of(&version, Some(temp.path()));
        assert_eq!(of(), Some(Protection::File(&LITERAL)));
        std::fs::write(temp.path().join("old.jar"), b"").unwrap();
        assert_eq!(of(), Some(Protection::File(&LITERAL)));
        let dir = temp
            .path()
            .join("org/apache/logging/log4j/log4j-core/2.15.0");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("log4j-core-2.15.0.jar"), b"").unwrap();
        assert_eq!(of(), None);
    }
}
