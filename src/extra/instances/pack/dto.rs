use std::path::PathBuf;

use super::record::Record;
#[cfg(feature = "curseforge")]
use crate::extra::curseforge::{BlockedFile, CurseForge};
use crate::extra::instances::{PackInfo, Skipped, SnapshotEvent};
use crate::extra::modrinth::MrpackFile;
use crate::extra::profiles::InstanceConfig;
#[cfg(feature = "resman-worlds")]
use crate::extra::resman::worlds::{BackupInfo, WorldProgress};

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct PackUpdateOptions {
    /// `None` leaves out what was left out before.
    pub skip: Option<Vec<String>>,
    /// Paths of [`PackPlan::kept`] to take from the pack all the same.
    pub take: Vec<String>,
    pub backup_worlds: bool,
    /// Needed for a modpack of CurseForge.
    #[cfg(feature = "curseforge")]
    pub curseforge: Option<CurseForge>,
    /// Where to look for files that only a browser may download.
    #[cfg(feature = "curseforge")]
    pub downloads: Option<PathBuf>,
}

impl Default for PackUpdateOptions {
    fn default() -> Self {
        Self {
            skip: None,
            take: Vec::new(),
            backup_worlds: true,
            #[cfg(feature = "curseforge")]
            curseforge: None,
            #[cfg(feature = "curseforge")]
            downloads: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct PackRepairOptions {
    /// The one that the instance is made of.
    pub archive: Option<PathBuf>,
    /// Empty means all that are missing.
    pub files: Vec<String>,
    /// Needed for the files of a modpack of CurseForge.
    #[cfg(feature = "curseforge")]
    pub curseforge: Option<CurseForge>,
    /// Where to look for files that only a browser may download.
    #[cfg(feature = "curseforge")]
    pub downloads: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PackFileUpdate {
    pub file: String,
    pub new_file: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeptReason {
    Changed,
    Dropped,
    Deleted,
    Occupied,
    Differs,
    NeedsArchive,
    /// Its folder is a symbolic link, which is never written through.
    Linked,
    /// It is on CurseForge, and its author lets only a browser download it.
    BrowserOnly,
    /// It is on CurseForge, which was not asked: there was no API key.
    NeedsKey,
    /// CurseForge does not have it any more.
    Gone,
}

impl KeptReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            KeptReason::Changed => "changed in the instance",
            KeptReason::Dropped => "changed in the instance, not in the pack any more",
            KeptReason::Deleted => "deleted from the instance",
            KeptReason::Occupied => "another file has this name",
            KeptReason::Differs => "differs from the pack",
            KeptReason::NeedsArchive => "missing, needs the .mrpack or .zip file",
            KeptReason::Linked => "in a folder that is a symbolic link",
            KeptReason::BrowserOnly => "missing, only a browser may download it",
            KeptReason::NeedsKey => "missing, needs an API key of CurseForge",
            KeptReason::Gone => "missing, not on CurseForge any more",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct KeptFile {
    pub path: String,
    pub reason: KeptReason,
}

/// Why a file that gives way is not simply an older one of the pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReplacedReason {
    /// Its content is not what the pack put there.
    Changed,
    /// Another version of a mod of the pack, installed in the instance.
    OtherVersion,
}

impl ReplacedReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            ReplacedReason::Changed => "changed in the instance",
            ReplacedReason::OtherVersion => "another version, put back to that of the pack",
        }
    }
}

/// A file of the user that the plan removes or writes over.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReplacedFile {
    pub path: String,
    pub reason: ReplacedReason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PackStep {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone)]
pub(super) enum Source {
    Download(MrpackFile),
    Archive {
        path: String,
        sha1: String,
    },
    /// On this computer, outside the pack.
    Here {
        from: PathBuf,
        sha1: String,
    },
}

/// Files to remove and the one that takes their place.
#[derive(Debug, Clone)]
pub(super) struct Action {
    /// Path and SHA-1 of each.
    pub remove: Vec<(String, String)>,
    pub put: Option<(String, Source)>,
}

/// What an update or a repair would do.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct PackPlan {
    pub instance: String,
    pub from: PackInfo,
    pub to: PackInfo,
    pub minecraft: Option<PackStep>,
    pub loader: Option<PackStep>,
    pub added: Vec<String>,
    pub updated: Vec<PackFileUpdate>,
    pub removed: Vec<String>,
    pub kept: Vec<KeptFile>,
    /// Those of [`PackPlan::updated`] that the user had changed.
    pub replaced: Vec<ReplacedFile>,
    /// Bytes, as far as the pack tells.
    pub download: u64,
    /// Files that only a browser may download. A repair looks for them again.
    #[cfg(feature = "curseforge")]
    pub blocked: Vec<BlockedFile>,
    /// Files of the pack that cannot be had or have no place in an instance.
    pub left_out: Vec<Skipped>,
    pub(super) repair: bool,
    #[cfg(feature = "curseforge")]
    pub(super) curseforge: Option<CurseForge>,
    pub(super) actions: Vec<Action>,
    pub(super) archive: Option<PathBuf>,
    /// `rml-pack.json` when the plan was made.
    pub(super) seen: Vec<u8>,
    pub(super) record: Option<Record>,
    pub(super) settings: Option<InstanceConfig>,
    pub(super) backup_worlds: bool,
}

impl PackPlan {
    /// Another version of the pack is a change even if its files are the same.
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty() && self.record.is_none()
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub enum PackEvent {
    Downloading {
        done: usize,
        total: usize,
    },
    /// Can take minutes.
    BackingUpWorld(String),
    /// How far the backup of the last named world is.
    #[cfg(feature = "resman-worlds")]
    WorldBackup(WorldProgress),
    Installing(String),
    Snapshot(SnapshotEvent),
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct PackReport {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    #[cfg(feature = "resman-worlds")]
    pub worlds: Vec<BackupInfo>,
    /// `None` if nothing changed.
    pub snapshot: Option<u64>,
}
