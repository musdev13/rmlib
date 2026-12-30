use std::fmt;
use std::path::{Path, PathBuf};

use crate::core::version::ErrorType;
use crate::extra::profiles::{ProfileError, ProfileKind};

#[derive(Debug)]
#[non_exhaustive]
pub enum InstanceError {
    InvalidName {
        name: String,
        reason: &'static str,
    },
    /// Names that differ only in case count as the same.
    AlreadyExists(String),
    NotFound(String),
    /// The game of this instance runs.
    Running(String),
    /// The directory has no `rml.json`.
    NotAnInstance(PathBuf),
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// `rml.json` cannot be parsed.
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    Config(musutils::fs::config::ConfigError),
    Profile(ProfileError),
    Version(ErrorType),
    /// Settings that cannot be stored or launched.
    InvalidSettings(String),
    /// A loader that rml or this build cannot install.
    UnsupportedLoader(String),
    NoLoaderRelease {
        loader: &'static str,
        minecraft: String,
    },
    /// Needed files are absent and installing is switched off.
    NotInstalled(String),
    ProfileMissing {
        username: String,
        kind: ProfileKind,
    },
    Java(String),
    Launch(String),
    /// A stop was asked for before the game was started.
    Stopped,
    /// The backup of worlds before a launch failed: the game was not started.
    #[cfg(feature = "resman-worlds")]
    WorldBackup(crate::extra::resman::worlds::WorldError),
    Pack(String),
    /// A rollback or an upgrade did not finish; see [`super::Snapshots::recover`].
    Interrupted(String),
    #[cfg(feature = "modrinth")]
    Modrinth(crate::extra::modrinth::ModrinthError),
    #[cfg(feature = "curseforge")]
    CurseForge(crate::extra::curseforge::CurseForgeError),
}

impl InstanceError {
    pub(super) fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.to_path_buf();
        move |source| InstanceError::Io { path, source }
    }
}

impl fmt::Display for InstanceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstanceError::InvalidName { name, reason } => {
                write!(f, "invalid instance name {name:?}: {reason}")
            }
            InstanceError::AlreadyExists(name) => write!(f, "instance '{name}' already exists"),
            InstanceError::NotFound(name) => write!(f, "instance '{name}' not found"),
            InstanceError::Running(name) => write!(f, "the game of instance '{name}' is running"),
            InstanceError::NotAnInstance(path) => {
                write!(f, "{} has no rml.json: not an instance", path.display())
            }
            InstanceError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            InstanceError::Json { path, source } => write!(f, "{}: {source}", path.display()),
            InstanceError::Config(e) => write!(f, "config error: {e}"),
            InstanceError::Profile(e) => write!(f, "{e}"),
            InstanceError::Version(e) => write!(f, "{e}"),
            InstanceError::InvalidSettings(msg) => f.write_str(msg),
            InstanceError::UnsupportedLoader(loader) => {
                write!(f, "unsupported mod loader: {loader}")
            }
            InstanceError::NoLoaderRelease { loader, minecraft } => {
                write!(f, "no {loader} release for Minecraft {minecraft}")
            }
            InstanceError::NotInstalled(what) => write!(f, "{what} is not installed"),
            InstanceError::ProfileMissing { username, kind } => write!(
                f,
                "{} profile '{username}' not found or unreadable",
                kind.as_dir()
            ),
            InstanceError::Java(msg) => write!(f, "java: {msg}"),
            InstanceError::Launch(msg) => f.write_str(msg),
            InstanceError::Stopped => f.write_str("stopped before the game was started"),
            #[cfg(feature = "resman-worlds")]
            InstanceError::WorldBackup(e) => write!(f, "backup of worlds before launch: {e}"),
            InstanceError::Pack(msg) => write!(f, "modpack: {msg}"),
            InstanceError::Interrupted(name) => write!(
                f,
                "a change of instance '{name}' did not finish; roll it back before playing"
            ),
            #[cfg(feature = "modrinth")]
            InstanceError::Modrinth(e) => write!(f, "{e}"),
            #[cfg(feature = "curseforge")]
            InstanceError::CurseForge(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for InstanceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            InstanceError::Io { source, .. } => Some(source),
            InstanceError::Json { source, .. } => Some(source),
            InstanceError::Config(e) => Some(e),
            InstanceError::Profile(e) => Some(e),
            InstanceError::Version(e) => Some(e),
            #[cfg(feature = "resman-worlds")]
            InstanceError::WorldBackup(e) => Some(e),
            #[cfg(feature = "modrinth")]
            InstanceError::Modrinth(e) => Some(e),
            #[cfg(feature = "curseforge")]
            InstanceError::CurseForge(e) => Some(e),
            _ => None,
        }
    }
}

impl From<musutils::fs::config::ConfigError> for InstanceError {
    fn from(e: musutils::fs::config::ConfigError) -> Self {
        InstanceError::Config(e)
    }
}

impl From<ErrorType> for InstanceError {
    fn from(e: ErrorType) -> Self {
        InstanceError::Version(e)
    }
}

impl From<ProfileError> for InstanceError {
    fn from(e: ProfileError) -> Self {
        InstanceError::Profile(e)
    }
}

#[cfg(feature = "modrinth")]
impl From<crate::extra::modrinth::ModrinthError> for InstanceError {
    fn from(e: crate::extra::modrinth::ModrinthError) -> Self {
        InstanceError::Modrinth(e)
    }
}

#[cfg(feature = "curseforge")]
impl From<crate::extra::curseforge::CurseForgeError> for InstanceError {
    fn from(e: crate::extra::curseforge::CurseForgeError) -> Self {
        InstanceError::CurseForge(e)
    }
}
