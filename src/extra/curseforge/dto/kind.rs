use serde::{Deserialize, Serialize};

/// The sections of the site that rmlib knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ProjectClass {
    Mod,
    Modpack,
    Resourcepack,
    Shader,
    Datapack,
    World,
    Plugin,
}

impl ProjectClass {
    pub const ALL: [Self; 7] = [
        Self::Mod,
        Self::Modpack,
        Self::Resourcepack,
        Self::Shader,
        Self::Datapack,
        Self::World,
        Self::Plugin,
    ];

    /// `classId` of the API.
    pub fn id(self) -> u32 {
        match self {
            Self::Mod => 6,
            Self::Modpack => 4471,
            Self::Resourcepack => 12,
            Self::Shader => 6552,
            Self::Datapack => 6945,
            Self::World => 17,
            Self::Plugin => 5,
        }
    }

    pub fn from_id(id: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|class| class.id() == id)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mod => "mod",
            Self::Modpack => "modpack",
            Self::Resourcepack => "resourcepack",
            Self::Shader => "shader",
            Self::Datapack => "datapack",
            Self::World => "world",
            Self::Plugin => "plugin",
        }
    }

    /// The folder of a game directory that its files go to.
    pub fn directory(self) -> Option<&'static str> {
        match self {
            Self::Mod => Some("mods"),
            Self::Resourcepack => Some("resourcepacks"),
            Self::Shader => Some("shaderpacks"),
            _ => None,
        }
    }
}

pub(crate) const FORGE: u32 = 1;
/// The names of the loaders with their numbers in the API.
pub const LOADERS: [(&str, u32); 6] = [
    ("forge", FORGE),
    ("cauldron", 2),
    ("liteloader", 3),
    ("fabric", 4),
    ("quilt", 5),
    ("neoforge", 6),
];

pub(crate) fn loader_number(name: &str) -> Option<u32> {
    let known = |(loader, _): &&(&str, u32)| loader.eq_ignore_ascii_case(name);
    LOADERS.iter().find(known).map(|(_, number)| *number)
}

/// A greater one is less stable.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum ReleaseType {
    #[default]
    Release,
    Beta,
    Alpha,
}

impl ReleaseType {
    pub(crate) fn from_number(number: u32) -> Self {
        match number {
            1 => Self::Release,
            2 => Self::Beta,
            _ => Self::Alpha,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Release => "release",
            Self::Beta => "beta",
            Self::Alpha => "alpha",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SearchSort {
    Relevance,
    Popularity,
    Downloads,
    Updated,
    Newest,
    Rating,
    Name,
    Author,
}

impl SearchSort {
    /// `sortField` and `sortOrder` of the API.
    pub(crate) fn query(self) -> (u32, &'static str) {
        match self {
            Self::Relevance => (13, "desc"),
            Self::Popularity => (2, "desc"),
            Self::Downloads => (6, "desc"),
            Self::Updated => (3, "desc"),
            Self::Newest => (11, "desc"),
            Self::Rating => (12, "desc"),
            Self::Name => (4, "asc"),
            Self::Author => (5, "asc"),
        }
    }
}
