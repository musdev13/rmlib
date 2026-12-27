use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug)]
#[non_exhaustive]
pub enum WorldError {
    /// Not a name of one folder in `saves`.
    InvalidName(String),
    NotFound(String),
    /// Neither a world folder nor a zip file of one: there is no `level.dat`.
    NotAWorld(PathBuf),
    /// Restoring would replace this world and that was not allowed.
    Exists(String),
    /// A running game holds `session.lock`.
    InUse(String),
    /// The files changed while they were being backed up.
    Changed(String),
    /// The world folder is a link and is not replaced.
    Symlink(PathBuf),
    BackupNotFound {
        world: String,
        backup: Option<String>,
    },
    /// The archive is damaged, unsafe or too large.
    Corrupt {
        path: PathBuf,
        reason: String,
    },
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// Nothing was changed.
    Cancelled,
}

impl WorldError {
    pub(super) fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.to_path_buf();
        move |source| WorldError::Io { path, source }
    }

    pub(super) fn corrupt(path: &Path, reason: impl fmt::Display) -> Self {
        WorldError::Corrupt {
            path: path.to_path_buf(),
            reason: reason.to_string(),
        }
    }
}

impl fmt::Display for WorldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WorldError::InvalidName(name) => write!(f, "invalid world name {name:?}"),
            WorldError::NotFound(name) => write!(f, "world '{name}' not found"),
            WorldError::NotAWorld(path) => {
                write!(
                    f,
                    "{} is not a world: there is no level.dat",
                    path.display()
                )
            }
            WorldError::Exists(name) => write!(f, "world '{name}' already exists"),
            WorldError::InUse(name) => write!(f, "world '{name}' is open in a running game"),
            WorldError::Changed(name) => {
                write!(f, "world '{name}' changed while it was being backed up")
            }
            WorldError::Symlink(path) => write!(
                f,
                "{} is a link: restore under another name instead",
                path.display()
            ),
            WorldError::BackupNotFound { world, backup } => match backup {
                Some(id) => write!(f, "world '{world}' has no backup '{id}'"),
                None => write!(f, "world '{world}' has no backup"),
            },
            WorldError::Corrupt { path, reason } => {
                write!(f, "bad backup {}: {reason}", path.display())
            }
            WorldError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            WorldError::Cancelled => f.write_str("operation cancelled"),
        }
    }
}

impl std::error::Error for WorldError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            WorldError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
