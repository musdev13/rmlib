use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug)]
#[non_exhaustive]
pub enum ServerError {
    /// Empty, with control characters or too long.
    InvalidName(String),
    /// Not `host`, `host:port` or `[v6]:port`.
    InvalidAddress(String),
    NotFound(String),
    /// More than one server fits; each is described with its index.
    Ambiguous {
        selector: String,
        matches: Vec<String>,
    },
    /// The server at this index is no longer the one that was listed.
    Changed(usize),
    /// A game started by rml runs in this directory and may rewrite the list.
    Running(PathBuf),
    /// The file is damaged or too large. It is left as it is.
    Corrupt {
        path: PathBuf,
        reason: String,
    },
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl ServerError {
    pub(super) fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.to_path_buf();
        move |source| ServerError::Io { path, source }
    }
}

impl fmt::Display for ServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ServerError::InvalidName(name) => write!(f, "invalid server name {name:?}"),
            ServerError::InvalidAddress(address) => write!(
                f,
                "invalid server address {address:?} (expected HOST[:PORT] or [IPv6]:PORT)"
            ),
            ServerError::NotFound(selector) => write!(f, "server {selector:?} not found"),
            ServerError::Ambiguous { selector, matches } => write!(
                f,
                "more than one server fits {selector:?}, use the index:\n  {}",
                matches.join("\n  ")
            ),
            ServerError::Changed(index) => write!(
                f,
                "the server list changed: number {index} is another server now"
            ),
            ServerError::Running(dir) => write!(
                f,
                "a game is running in {}; close it before changing its server list",
                dir.display()
            ),
            ServerError::Corrupt { path, reason } => {
                write!(f, "{} is damaged: {reason}", path.display())
            }
            ServerError::Io { path, source } => write!(f, "{}: {source}", path.display()),
        }
    }
}

impl std::error::Error for ServerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ServerError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
