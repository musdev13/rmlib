use std::fmt;

use super::blocked::BlockedFile;
use crate::core::download::DownloadError;

#[derive(Debug)]
#[non_exhaustive]
pub enum CurseForgeError {
    Http(reqwest::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
    /// No key, or one that cannot be a key.
    InvalidKey,
    /// The key is wrong, or was used too much: CurseForge answers both alike.
    Refused,
    RateLimited {
        retry_after: Option<u64>,
    },
    NotFound(String),
    Status {
        code: u16,
        body: String,
    },
    InvalidResponse(String),
    HashMismatch {
        expected: String,
        actual: String,
    },
    /// Its author lets only a browser download it.
    Blocked(Box<BlockedFile>),
    NoCompatibleFile(String),
    UnsupportedContentType(String),
    InvalidArgument(String),
}

impl fmt::Display for CurseForgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CurseForgeError::Http(e) => write!(f, "http error: {e}"),
            CurseForgeError::Io(e) => write!(f, "io error: {e}"),
            CurseForgeError::Json(e) => write!(f, "json error: {e}"),
            CurseForgeError::InvalidKey => {
                f.write_str("the CurseForge API key is empty or has characters no key has")
            }
            CurseForgeError::Refused => f.write_str(
                "CurseForge refused the API key: check it, or try later if it was used a lot",
            ),
            CurseForgeError::RateLimited { retry_after } => match retry_after {
                Some(s) => write!(f, "too many requests to CurseForge, retry after {s}s"),
                None => f.write_str("too many requests to CurseForge, retry later"),
            },
            CurseForgeError::NotFound(what) => write!(f, "not found on CurseForge: {what}"),
            CurseForgeError::Status { code, body } => {
                write!(f, "CurseForge answered with status {code}: {body}")
            }
            CurseForgeError::InvalidResponse(msg) => write!(f, "invalid response: {msg}"),
            CurseForgeError::HashMismatch { expected, actual } => {
                write!(f, "hash mismatch: expected {expected}, got {actual}")
            }
            CurseForgeError::Blocked(file) => write!(
                f,
                "the author of {} lets only a browser download it: {}",
                file.title, file.page
            ),
            CurseForgeError::NoCompatibleFile(msg) => write!(f, "no compatible file: {msg}"),
            CurseForgeError::UnsupportedContentType(t) => {
                write!(f, "unsupported content type: {t}")
            }
            CurseForgeError::InvalidArgument(msg) => write!(f, "invalid argument: {msg}"),
        }
    }
}

impl std::error::Error for CurseForgeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CurseForgeError::Http(e) => Some(e),
            CurseForgeError::Io(e) => Some(e),
            CurseForgeError::Json(e) => Some(e),
            _ => None,
        }
    }
}

impl From<reqwest::Error> for CurseForgeError {
    fn from(e: reqwest::Error) -> Self {
        CurseForgeError::Http(e)
    }
}

impl From<std::io::Error> for CurseForgeError {
    fn from(e: std::io::Error) -> Self {
        CurseForgeError::Io(e)
    }
}

impl From<serde_json::Error> for CurseForgeError {
    fn from(e: serde_json::Error) -> Self {
        CurseForgeError::Json(e)
    }
}

impl From<DownloadError> for CurseForgeError {
    fn from(e: DownloadError) -> Self {
        match e {
            DownloadError::Request(e) => e.into(),
            DownloadError::Status { code: 401, .. } => CurseForgeError::Refused,
            DownloadError::Status { code, url } => CurseForgeError::Status {
                code,
                body: format!("download failed for {url}"),
            },
            DownloadError::Io(e) => e.into(),
            DownloadError::HashMismatch { expected, actual } => {
                CurseForgeError::HashMismatch { expected, actual }
            }
            DownloadError::NoUrl => CurseForgeError::InvalidResponse("no download URL".into()),
        }
    }
}
