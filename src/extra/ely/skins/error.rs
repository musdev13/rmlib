use std::fmt;

use crate::core::secret::SecretError;

#[derive(Debug)]
pub enum ElySkinsError {
    Http(reqwest::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
    Config(musutils::fs::config::ConfigError),
    Database(rusqlite::Error),
    /// The server answered with a non-success HTTP status.
    Status {
        code: u16,
        body: String,
    },
    /// The site rejected the request; it usually does so with HTTP 200.
    Api(String),
    NotFound(String),
    /// No session was given, or the site no longer accepts it.
    NotAuthenticated(String),
    /// The skin belongs to another account.
    NotOwner(u64),
    InvalidArgument(String),
    InvalidResponse(String),
    /// A browser cookie store could not be used.
    Browser(String),
    /// A saved session is damaged, or was encrypted by another user or computer.
    Unreadable(String),
}

impl fmt::Display for ElySkinsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http(e) => write!(f, "Ely.by request failed: {e}"),
            Self::Io(e) => write!(f, "io error: {e}"),
            Self::Json(e) => write!(f, "json error: {e}"),
            Self::Config(e) => write!(f, "config error: {e}"),
            Self::Database(e) => write!(f, "cookie database error: {e}"),
            Self::Status { code, body } => write!(f, "Ely.by HTTP {code}: {body}"),
            Self::Api(message) => write!(f, "Ely.by rejected the request: {message}"),
            Self::NotFound(what) => write!(f, "not found: {what}"),
            Self::NotAuthenticated(message) => write!(f, "no valid Ely.by session: {message}"),
            Self::NotOwner(id) => write!(f, "skin {id} belongs to another account"),
            Self::InvalidArgument(message) => write!(f, "invalid argument: {message}"),
            Self::InvalidResponse(message) => write!(f, "invalid Ely.by response: {message}"),
            Self::Browser(message) => write!(f, "browser import failed: {message}"),
            Self::Unreadable(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ElySkinsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Http(e) => Some(e),
            Self::Io(e) => Some(e),
            Self::Json(e) => Some(e),
            Self::Config(e) => Some(e),
            Self::Database(e) => Some(e),
            _ => None,
        }
    }
}

impl From<reqwest::Error> for ElySkinsError {
    fn from(e: reqwest::Error) -> Self {
        Self::Http(e)
    }
}

impl From<std::io::Error> for ElySkinsError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<serde_json::Error> for ElySkinsError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

impl From<SecretError> for ElySkinsError {
    fn from(e: SecretError) -> Self {
        match e {
            SecretError::Io(e) => Self::Io(e),
            SecretError::Json(e) => Self::Json(e),
            SecretError::Unreadable(message) | SecretError::Closed(message) => {
                Self::Unreadable(message)
            }
        }
    }
}

impl From<musutils::fs::config::ConfigError> for ElySkinsError {
    fn from(e: musutils::fs::config::ConfigError) -> Self {
        Self::Config(e)
    }
}

impl From<rusqlite::Error> for ElySkinsError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e)
    }
}
