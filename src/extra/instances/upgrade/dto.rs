use std::fmt;
use std::path::PathBuf;

#[cfg(feature = "curseforge")]
use crate::extra::curseforge::{BlockedFile, CurseForge};
use crate::extra::instances::SnapshotEvent;
use crate::extra::modrinth::VersionType;

/// What an upgrade is about: one folder of the instance.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum UpgradeKind {
    #[default]
    Mods,
    ResourcePacks,
    Shaders,
    /// The plugins of a server; instances have none.
    Plugins,
}

impl UpgradeKind {
    /// The folder inside the instance.
    pub fn directory(self) -> &'static str {
        match self {
            UpgradeKind::Mods => "mods",
            UpgradeKind::ResourcePacks => "resourcepacks",
            UpgradeKind::Shaders => "shaderpacks",
            UpgradeKind::Plugins => "plugins",
        }
    }

    /// Jars, which have dependencies.
    pub(super) fn is_code(self) -> bool {
        matches!(self, UpgradeKind::Mods | UpgradeKind::Plugins)
    }

    pub(super) fn extension(self) -> &'static str {
        match self {
            UpgradeKind::Mods | UpgradeKind::Plugins => "jar",
            UpgradeKind::ResourcePacks | UpgradeKind::Shaders => "zip",
        }
    }
}

impl fmt::Display for UpgradeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            UpgradeKind::Mods => "mods",
            UpgradeKind::ResourcePacks => "resource packs",
            UpgradeKind::Shaders => "shaders",
            UpgradeKind::Plugins => "plugins",
        })
    }
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct UpgradeOptions {
    pub kind: UpgradeKind,
    /// The least stable releases to consider: `Beta` also takes releases.
    pub channel: VersionType,
    /// File names in the folder of `kind`, with or without `.disabled`; empty means all.
    pub files: Vec<String>,
    /// To ask CurseForge about the files that Modrinth does not know.
    #[cfg(feature = "curseforge")]
    pub curseforge: Option<CurseForge>,
    /// Where to look for files that only a browser may download.
    #[cfg(feature = "curseforge")]
    pub downloads: Option<PathBuf>,
}

impl Default for UpgradeOptions {
    fn default() -> Self {
        Self {
            kind: UpgradeKind::Mods,
            channel: VersionType::Release,
            files: Vec::new(),
            #[cfg(feature = "curseforge")]
            curseforge: None,
            #[cfg(feature = "curseforge")]
            downloads: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ModSource {
    #[default]
    Modrinth,
    CurseForge,
}

impl ModSource {
    pub fn as_str(self) -> &'static str {
        match self {
            ModSource::Modrinth => "modrinth",
            ModSource::CurseForge => "curseforge",
        }
    }
}

impl fmt::Display for ModSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ModSource::Modrinth => "Modrinth",
            ModSource::CurseForge => "CurseForge",
        })
    }
}

/// A file as the plan saw it or as it has to be downloaded.
#[derive(Debug, Clone)]
pub(crate) struct Download {
    pub url: String,
    pub sha1: String,
    /// CurseForge does not tell it.
    pub sha512: Option<String>,
    pub size: u64,
    /// The player has downloaded it already.
    pub here: Option<PathBuf>,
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
    pub source: ModSource,
    pub(crate) old_sha1: String,
    pub(crate) download: Download,
}

/// A required dependency that is not installed yet.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct NewMod {
    pub file: String,
    pub project_id: String,
    pub version: String,
    pub needed_by: String,
    pub source: ModSource,
    pub(crate) download: Download,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SkippedMod {
    pub file: String,
    pub reason: String,
}

/// A required dependency that is left out: Modrinth does not tell for which loader
/// of a file it is, and this one has versions only for the other loaders.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OtherLoaderDependency {
    pub file: String,
    pub project_id: String,
    pub title: String,
    pub loaders: Vec<String>,
}

impl fmt::Display for OtherLoaderDependency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self.title.as_str() {
            "" => &self.project_id,
            title => title,
        };
        let loaders = self.loaders.join(", ");
        write!(f, "{name}: {} needs it only on {loaders}", self.file)
    }
}

/// Why a plan is not applied unless asked to ignore it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Problem {
    /// `file` declares that it does not work with `other`.
    Incompatible { file: String, other: String },
    /// No version of the required project fits, or it cannot be installed.
    MissingDependency {
        file: String,
        project_id: String,
        /// The name of the project, empty if it is not known.
        title: String,
    },
    /// The required project does not run on servers.
    ClientOnlyDependency {
        file: String,
        project_id: String,
        title: String,
    },
    /// `file` declares that it requires another version of the mod or loader `dependency`.
    /// Only known once the files are downloaded, see `apply_upgrade`.
    WrongVersion {
        file: String,
        dependency: String,
        /// As in the file: `>=1.0.0`, `[1.0,2.0)`.
        wanted: String,
        version: String,
    },
    /// A required dependency is installed but disabled.
    DisabledDependency { file: String, dependency: String },
    /// The mod is installed already as `other`. Only known once the files are downloaded.
    SameMod { file: String, other: String },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Incompatible { file, other } => {
                write!(f, "{file} is incompatible with {other}")
            }
            Problem::MissingDependency {
                file,
                project_id,
                title,
            } => {
                write!(f, "{file} requires ")?;
                match title.as_str() {
                    "" => write!(f, "project {project_id}")?,
                    title => write!(f, "{title} ({project_id})")?,
                }
                f.write_str(", which cannot be installed")
            }
            Problem::ClientOnlyDependency {
                file,
                project_id,
                title,
            } => {
                let name = if title.is_empty() { project_id } else { title };
                write!(f, "{file} requires {name}, which does not run on servers")
            }
            Problem::WrongVersion {
                file,
                dependency,
                wanted,
                version,
            } => write!(f, "{file} requires {dependency} {wanted}, not {version}"),
            Problem::DisabledDependency { file, dependency } => {
                write!(f, "{file} requires {dependency}, which is disabled")
            }
            Problem::SameMod { file, other } => {
                write!(f, "{file} is the same mod as {other}, which is installed")
            }
        }
    }
}

/// What an upgrade would do; nothing is changed until it is applied.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct UpgradePlan {
    pub kind: UpgradeKind,
    /// The name of the instance, or of the server.
    pub instance: String,
    pub game_version: String,
    /// `minecraft` for resource packs; for shaders the loaders of the installed
    /// ones, separated by commas, or empty if there are none.
    pub loader: String,
    pub upgrades: Vec<ModUpgrade>,
    pub added: Vec<NewMod>,
    /// Files no asked site knows; they are left alone.
    pub unknown: Vec<String>,
    pub up_to_date: Vec<String>,
    /// Other files left as they are, and why.
    pub skipped: Vec<SkippedMod>,
    pub other_loaders: Vec<OtherLoaderDependency>,
    pub problems: Vec<Problem>,
    /// Files of CurseForge that only a browser may download.
    #[cfg(feature = "curseforge")]
    pub blocked: Vec<BlockedFile>,
    /// Whether CurseForge was asked about what Modrinth does not know.
    pub asked_curseforge: bool,
    /// Why it gave no answer. The rest of the plan is as without it.
    pub curseforge_error: Option<String>,
    #[cfg(feature = "curseforge")]
    pub(crate) curseforge: Option<CurseForge>,
    /// The directory of the server it was made for; `None` for an instance.
    pub(crate) server: Option<std::path::PathBuf>,
}

impl UpgradePlan {
    /// What the files have to fit, for people: `Minecraft 1.21.1, fabric`.
    pub fn target(&self) -> String {
        let separator = if self.loader.is_empty() { "" } else { ", " };
        format!("Minecraft {}{separator}{}", self.game_version, self.loader)
    }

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
    /// A downloaded file is about to be put into its folder.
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
