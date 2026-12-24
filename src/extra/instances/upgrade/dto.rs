use std::fmt;

use crate::extra::instances::SnapshotEvent;
use crate::extra::modrinth::VersionType;

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct UpgradeOptions {
    /// The least stable releases to consider: `Beta` also takes releases.
    pub channel: VersionType,
    /// File names in `mods`, with or without `.disabled`; empty means all.
    pub files: Vec<String>,
}

impl Default for UpgradeOptions {
    fn default() -> Self {
        Self {
            channel: VersionType::Release,
            files: Vec::new(),
        }
    }
}

/// A file as the plan saw it or as it has to be downloaded.
#[derive(Debug, Clone)]
pub(super) struct Download {
    pub url: String,
    pub sha1: String,
    pub sha512: String,
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ModUpgrade {
    /// File name now, with `.disabled` if so.
    pub file: String,
    pub new_file: String,
    pub enabled: bool,
    pub project_id: String,
    pub from_version: String,
    pub to_version: String,
    pub(super) old_sha1: String,
    pub(super) download: Download,
}

/// A required dependency that is not installed yet.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct NewMod {
    pub file: String,
    pub project_id: String,
    pub version: String,
    pub needed_by: String,
    pub(super) download: Download,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SkippedMod {
    pub file: String,
    pub reason: String,
}

/// Why a plan is not applied unless asked to ignore it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Problem {
    /// `file` declares that it does not work with `other`.
    Incompatible { file: String, other: String },
    /// No version of the required project fits, or it cannot be installed.
    MissingDependency { file: String, project_id: String },
    /// A required dependency is installed but disabled.
    DisabledDependency { file: String, dependency: String },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Incompatible { file, other } => {
                write!(f, "{file} is incompatible with {other}")
            }
            Problem::MissingDependency { file, project_id } => write!(
                f,
                "{file} requires project {project_id}, which cannot be installed"
            ),
            Problem::DisabledDependency { file, dependency } => {
                write!(f, "{file} requires {dependency}, which is disabled")
            }
        }
    }
}

/// What an upgrade would do; nothing is changed until it is applied.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct UpgradePlan {
    pub instance: String,
    pub game_version: String,
    pub loader: String,
    pub upgrades: Vec<ModUpgrade>,
    pub added: Vec<NewMod>,
    /// Jars Modrinth does not know; they are left alone.
    pub unknown: Vec<String>,
    pub up_to_date: Vec<String>,
    /// Known jars left as they are, and why.
    pub skipped: Vec<SkippedMod>,
    pub problems: Vec<Problem>,
}

impl UpgradePlan {
    /// Whether applying would change nothing.
    pub fn is_empty(&self) -> bool {
        self.upgrades.is_empty() && self.added.is_empty()
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub enum UpgradeEvent {
    Downloading {
        file: String,
        done: usize,
        total: usize,
    },
    /// A downloaded file is about to be put into `mods`.
    Installing(String),
    Snapshot(SnapshotEvent),
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UpgradeReport {
    pub upgraded: usize,
    pub added: usize,
    /// The automatic snapshot of the state before; `None` if nothing changed.
    pub snapshot: Option<u64>,
}
