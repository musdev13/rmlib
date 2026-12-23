use std::fmt;
use std::path::{Path, PathBuf};

use super::dto::Problem;
use crate::extra::instances::{InstanceError, SnapshotError};
use crate::extra::modrinth::ModrinthError;
use crate::extra::resman::mods::ModError;

#[derive(Debug)]
#[non_exhaustive]
pub enum UpgradeError {
    Instance(InstanceError),
    Snapshot(SnapshotError),
    Modrinth(ModrinthError),
    /// The mod lock file cannot be read or written.
    Lock(ModError),
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The instance has no mod loader, so no mod version fits it.
    NoLoader(String),
    NoSuchMod(String),
    /// `mods` leads out of the instance.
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
            UpgradeError::Lock(e) => write!(f, "mod lock: {e}"),
            UpgradeError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            UpgradeError::NoLoader(name) => {
                write!(f, "instance '{name}' has no mod loader")
            }
            UpgradeError::NoSuchMod(file) => write!(f, "no mod file named {file:?}"),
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

impl From<ModError> for UpgradeError {
    fn from(e: ModError) -> Self {
        UpgradeError::Lock(e)
    }
}
