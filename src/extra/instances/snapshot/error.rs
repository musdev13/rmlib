use std::fmt;
use std::path::{Path, PathBuf};

use crate::extra::instances::InstanceError;

#[derive(Debug)]
#[non_exhaustive]
pub enum SnapshotError {
    Instance(InstanceError),
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// A snapshot or journal file cannot be read, or names a path it must not.
    Invalid {
        path: PathBuf,
        reason: String,
    },
    NotFound(u64),
    /// The instance has no snapshot yet.
    Empty,
    /// Stored files of a snapshot are missing or damaged; nothing was changed.
    Corrupt {
        id: u64,
        files: Vec<String>,
    },
    /// A file name that cannot be stored.
    UnsupportedName(PathBuf),
    /// Another operation holds the snapshot store of this instance.
    Busy,
    /// The rollback failed and the previous state was restored.
    RolledBack(Box<SnapshotError>),
    /// The change failed and so did restoring the previous state. The journal stays:
    /// the next recovery retries from the snapshot `snapshot`.
    Unrestored {
        cause: String,
        restore: Box<SnapshotError>,
        snapshot: u64,
    },
}

impl SnapshotError {
    pub(super) fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.to_path_buf();
        move |source| SnapshotError::Io { path, source }
    }

    pub(super) fn invalid(path: &Path, reason: impl fmt::Display) -> Self {
        SnapshotError::Invalid {
            path: path.to_path_buf(),
            reason: reason.to_string(),
        }
    }
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SnapshotError::Instance(e) => write!(f, "{e}"),
            SnapshotError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            SnapshotError::Invalid { path, reason } => write!(f, "{}: {reason}", path.display()),
            SnapshotError::NotFound(id) => write!(f, "snapshot {id} not found"),
            SnapshotError::Empty => f.write_str("the instance has no snapshots"),
            SnapshotError::Corrupt { id, files } => write!(
                f,
                "snapshot {id} is damaged, nothing was changed: {}",
                files.join(", ")
            ),
            SnapshotError::UnsupportedName(path) => {
                write!(f, "{}: the file name is not UTF-8", path.display())
            }
            SnapshotError::Busy => f.write_str("another operation is changing this instance"),
            SnapshotError::RolledBack(cause) => {
                write!(
                    f,
                    "rollback failed, the previous state was restored: {cause}"
                )
            }
            SnapshotError::Unrestored {
                cause,
                restore,
                snapshot,
            } => write!(
                f,
                "{cause}; restoring snapshot {snapshot} also failed: {restore}. \
                 Fix the cause and roll back again to finish the recovery"
            ),
        }
    }
}

impl std::error::Error for SnapshotError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            SnapshotError::Instance(e) => Some(e),
            SnapshotError::Io { source, .. } => Some(source),
            SnapshotError::RolledBack(e) => Some(e.as_ref()),
            SnapshotError::Unrestored { restore, .. } => Some(restore.as_ref()),
            _ => None,
        }
    }
}

impl From<InstanceError> for SnapshotError {
    fn from(e: InstanceError) -> Self {
        SnapshotError::Instance(e)
    }
}
