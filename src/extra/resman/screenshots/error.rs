use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug)]
#[non_exhaustive]
pub enum ScreenshotError {
    /// Not a name of one PNG or JPEG file.
    InvalidName(String),
    NotFound(String),
    /// A link, a directory or a special file.
    NotRegular(PathBuf),
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl ScreenshotError {
    pub(super) fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.to_path_buf();
        move |source| ScreenshotError::Io { path, source }
    }
}

impl fmt::Display for ScreenshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScreenshotError::InvalidName(name) => write!(f, "invalid screenshot name {name:?}"),
            ScreenshotError::NotFound(name) => write!(f, "screenshot '{name}' not found"),
            ScreenshotError::NotRegular(path) => {
                write!(f, "{} is not a regular file", path.display())
            }
            ScreenshotError::Io { path, source } => write!(f, "{}: {source}", path.display()),
        }
    }
}

impl std::error::Error for ScreenshotError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ScreenshotError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
