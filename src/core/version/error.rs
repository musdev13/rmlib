use std::fmt;
use std::path::Path;

use musutils::http::HttpError;

#[derive(Debug)]
pub enum ErrorType {
    Http(HttpError),
    Io(std::io::Error),
    Json(serde_json::Error),
    Config(musutils::fs::config::ConfigError),
    NotFound(String),
    InvalidData(String),
    NoSource,
    // Install finished, but some files failed to download; rerunning retries only them
    Incomplete { libraries: usize, assets: usize },
    Installer(String),
    Java(String),
    Cancelled,
}

impl fmt::Display for ErrorType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorType::Http(e) => write!(f, "http error: {e}"),
            ErrorType::Io(e) => write!(f, "io error: {e}"),
            ErrorType::Json(e) => write!(f, "json error: {e}"),
            ErrorType::Config(e) => write!(f, "config error: {e}"),
            ErrorType::NotFound(id) => write!(f, "version with id '{id}' not found"),
            ErrorType::InvalidData(msg) => write!(f, "invalid version data: {msg}"),
            ErrorType::NoSource => write!(f, "neither version_id nor json_path was provided"),
            ErrorType::Incomplete { libraries, assets } => write!(
                f,
                "installation incomplete: {libraries} library and {assets} asset download(s) failed; rerun install to retry"
            ),
            ErrorType::Installer(msg) => write!(f, "mod loader installer failed: {msg}"),
            ErrorType::Java(msg) => write!(f, "java runtime install failed: {msg}"),
            ErrorType::Cancelled => write!(f, "operation cancelled"),
        }
    }
}

impl std::error::Error for ErrorType {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ErrorType::Http(e) => Some(e),
            ErrorType::Io(e) => Some(e),
            ErrorType::Json(e) => Some(e),
            ErrorType::Config(e) => Some(e),
            _ => None,
        }
    }
}

// std::io::Error does not say which file it is about
pub(crate) fn with_path(path: &Path) -> impl FnOnce(std::io::Error) -> ErrorType {
    move |e| {
        ErrorType::Io(std::io::Error::new(
            e.kind(),
            format!("{}: {e}", path.display()),
        ))
    }
}

impl From<HttpError> for ErrorType {
    fn from(e: HttpError) -> Self {
        match e {
            HttpError::Io(e) if e.kind() == std::io::ErrorKind::StorageFull => ErrorType::Io(e),
            e => ErrorType::Http(e),
        }
    }
}

impl From<std::io::Error> for ErrorType {
    fn from(e: std::io::Error) -> Self {
        ErrorType::Io(e)
    }
}

impl From<serde_json::Error> for ErrorType {
    fn from(e: serde_json::Error) -> Self {
        ErrorType::Json(e)
    }
}

impl From<musutils::fs::config::ConfigError> for ErrorType {
    fn from(e: musutils::fs::config::ConfigError) -> Self {
        ErrorType::Config(e)
    }
}
