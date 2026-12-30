use serde::{Deserialize, Serialize};

use super::kind::{FORGE, LOADERS, ReleaseType, loader_number};
use super::or_default;

const SHA1: u32 = 1;
const INCOMPATIBLE: u32 = 5;
const REQUIRED: u32 = 3;

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct FileHash {
    #[serde(deserialize_with = "or_default")]
    pub value: String,
    /// 1 is SHA-1, 2 is MD5.
    pub algo: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Dependency {
    pub mod_id: u32,
    pub relation_type: u32,
}

impl Dependency {
    pub fn is_required(&self) -> bool {
        self.relation_type == REQUIRED
    }

    pub fn is_incompatible(&self) -> bool {
        self.relation_type == INCOMPATIBLE
    }

    pub fn as_str(&self) -> &'static str {
        match self.relation_type {
            1 => "embedded",
            2 => "optional",
            REQUIRED => "required",
            4 => "tool",
            INCOMPATIBLE => "incompatible",
            6 => "include",
            _ => "unknown",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FileIndex {
    #[serde(deserialize_with = "or_default")]
    pub game_version: String,
    pub file_id: u32,
    #[serde(deserialize_with = "or_default")]
    pub filename: String,
    pub release_type: u32,
    pub mod_loader: Option<u32>,
}

/// One release of a project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ProjectFile {
    pub id: u32,
    #[serde(default)]
    pub mod_id: u32,
    #[serde(default = "yes")]
    pub is_available: bool,
    #[serde(default, deserialize_with = "or_default")]
    pub display_name: String,
    #[serde(default, deserialize_with = "or_default")]
    pub file_name: String,
    #[serde(default)]
    pub release_type: u32,
    #[serde(default, deserialize_with = "or_default")]
    pub hashes: Vec<FileHash>,
    #[serde(default, deserialize_with = "or_default")]
    pub file_date: String,
    #[serde(default, deserialize_with = "or_default")]
    pub file_length: u64,
    #[serde(default, deserialize_with = "or_default")]
    pub download_count: u64,
    /// Empty if only a browser may download it, see
    /// [`Project::download_url`](super::Project::download_url).
    #[serde(default, deserialize_with = "or_default")]
    pub download_url: String,
    /// Minecraft versions, and among them the names of loaders and `Client` or `Server`.
    #[serde(default, deserialize_with = "or_default")]
    pub game_versions: Vec<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub dependencies: Vec<Dependency>,
    #[serde(default)]
    pub is_server_pack: Option<bool>,
    #[serde(default)]
    pub is_early_access_content: Option<bool>,
    #[serde(default, deserialize_with = "or_default")]
    pub file_fingerprint: u64,
}

impl ProjectFile {
    pub fn sha1(&self) -> Option<String> {
        let is_sha1 = |hash: &&FileHash| {
            hash.algo == SHA1
                && hash.value.len() == 40
                && hash.value.bytes().all(|b| b.is_ascii_hexdigit())
        };
        let found = self.hashes.iter().find(is_sha1);
        found.map(|hash| hash.value.to_ascii_lowercase())
    }

    pub fn channel(&self) -> ReleaseType {
        ReleaseType::from_number(self.release_type)
    }

    /// The names of [`LOADERS`] that it is for.
    pub fn loaders(&self) -> Vec<&'static str> {
        let named = |name: &str| self.game_versions.iter().any(|v| is_loader(v, name));
        let names = LOADERS.iter().map(|(name, _)| *name);
        names.filter(|name| named(name)).collect()
    }

    pub fn minecraft_versions(&self) -> Vec<&str> {
        let is_version = |v: &&str| v.starts_with(|c: char| c.is_ascii_digit());
        let all = self.game_versions.iter().map(String::as_str);
        all.filter(is_version).collect()
    }

    pub fn supports_game_version(&self, version: &str) -> bool {
        self.game_versions.iter().any(|v| v == version)
    }

    /// A file that names no loader is for Forge: once there was no other one.
    pub fn supports_loader(&self, loader: &str) -> bool {
        self.game_versions.iter().any(|v| is_loader(v, loader))
            || loader_number(loader) == Some(FORGE) && self.loaders().is_empty()
    }

    /// Neither removed, nor sold, nor a pack for servers.
    pub fn is_usable(&self) -> bool {
        self.is_available
            && self.is_server_pack != Some(true)
            && self.is_early_access_content != Some(true)
    }
}

fn is_loader(version: &str, loader: &str) -> bool {
    loader_number(loader).is_some() && version.eq_ignore_ascii_case(loader)
}
