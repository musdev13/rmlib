use std::fmt;
use std::path::{Path, PathBuf};

use super::dto::{Problem, UpgradeKind};
#[cfg(feature = "curseforge")]
use crate::extra::curseforge::CurseForgeError;
use crate::extra::instances::{InstanceError, SnapshotError};
use crate::extra::modrinth::ModrinthError;
#[cfg(feature = "resman-mods")]
use crate::extra::resman::mods::ModError;

#[derive(Debug)]
#[non_exhaustive]
pub enum UpgradeError {
    Instance(InstanceError),
    Snapshot(SnapshotError),
    Modrinth(ModrinthError),
    #[cfg(feature = "curseforge")]
    CurseForge(CurseForgeError),
    /// The mod lock file cannot be read or written.
    #[cfg(feature = "resman-mods")]
    Lock(ModError),
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The instance has no mod loader, so no mod version fits it.
    NoLoader(String),
    /// The instance has no Minecraft version, so no pack version fits it.
    NoVersion(String),
    NoSuchMod(String),
    NoSuchPack(String),
    /// This build of the library lacks the feature for it.
    Unsupported(UpgradeKind),
    /// The project does not run on servers.
    ClientOnly {
        project_id: String,
        title: String,
    },
    /// A plan for a server; `Servers::apply_content` applies it.
    ServerPlan,
    /// The game would overwrite the chosen packs when it closes.
    Running(String),
    /// The folder, or a settings file that names a pack, leads out of the instance.
    LinkedModsDir(PathBuf),
    /// A file differs from what the plan saw; nothing was changed.
    Changed(String),
    Blocked(Vec<Problem>),
    /// The upgrade failed and the previous state was restored.
    RolledBack(Box<UpgradeError>),
}

impl UpgradeError {
    pub(super) fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.to_path_buf();
        move |source| UpgradeError::Io { path, source }
    }
}

impl fmt::Display for UpgradeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UpgradeError::Instance(e) => write!(f, "{e}"),
            UpgradeError::Snapshot(e) => write!(f, "{e}"),
            UpgradeError::Modrinth(e) => write!(f, "{e}"),
            #[cfg(feature = "curseforge")]
            UpgradeError::CurseForge(e) => write!(f, "{e}"),
            #[cfg(feature = "resman-mods")]
            UpgradeError::Lock(e) => write!(f, "mod lock: {e}"),
            UpgradeError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            UpgradeError::NoLoader(name) => {
                write!(f, "instance '{name}' has no mod loader")
            }
            UpgradeError::NoVersion(name) => {
                write!(f, "instance '{name}' has no Minecraft version")
            }
            UpgradeError::NoSuchMod(file) => write!(f, "no mod file named {file:?}"),
            UpgradeError::NoSuchPack(file) => write!(f, "no zipped pack named {file:?}"),
            UpgradeError::Unsupported(kind) => write!(f, "this build cannot upgrade {kind}"),
            UpgradeError::ClientOnly { project_id, title } => {
                let name = if title.is_empty() { project_id } else { title };
                write!(f, "{name} does not run on servers, only on clients")
            }
            UpgradeError::ServerPlan => f.write_str("this plan was made for a server"),
            UpgradeError::Running(name) => write!(
                f,
                "instance '{name}' is running; close the game before upgrading its packs"
            ),
            UpgradeError::LinkedModsDir(path) => write!(
                f,
                "{} is a symbolic link; refusing to change files outside the instance",
                path.display()
            ),
            UpgradeError::Changed(file) => write!(
                f,
                "{file} changed since the plan was made; nothing was changed"
            ),
            UpgradeError::Blocked(problems) => {
                f.write_str("the upgrade is blocked")?;
                for problem in problems {
                    write!(f, "; {problem}")?;
                }
                Ok(())
            }
            UpgradeError::RolledBack(cause) => write!(
                f,
                "upgrade failed, the previous state was restored: {cause}"
            ),
        }
    }
}

impl std::error::Error for UpgradeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            UpgradeError::Instance(e) => Some(e),
            UpgradeError::Snapshot(e) => Some(e),
            UpgradeError::Modrinth(e) => Some(e),
            #[cfg(feature = "curseforge")]
            UpgradeError::CurseForge(e) => Some(e),
            #[cfg(feature = "resman-mods")]
            UpgradeError::Lock(e) => Some(e),
            UpgradeError::Io { source, .. } => Some(source),
            UpgradeError::RolledBack(e) => Some(e.as_ref()),
            _ => None,
        }
    }
}

impl From<InstanceError> for UpgradeError {
    fn from(e: InstanceError) -> Self {
        UpgradeError::Instance(e)
    }
}

impl From<SnapshotError> for UpgradeError {
    fn from(e: SnapshotError) -> Self {
        UpgradeError::Snapshot(e)
    }
}

impl From<ModrinthError> for UpgradeError {
    fn from(e: ModrinthError) -> Self {
        UpgradeError::Modrinth(e)
    }
}

#[cfg(feature = "curseforge")]
impl From<CurseForgeError> for UpgradeError {
    fn from(e: CurseForgeError) -> Self {
        UpgradeError::CurseForge(e)
    }
}

#[cfg(feature = "resman-mods")]
impl From<ModError> for UpgradeError {
    fn from(e: ModError) -> Self {
        UpgradeError::Lock(e)
    }
}
