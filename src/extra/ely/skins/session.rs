use std::fmt;
use std::path::{Path, PathBuf};

use reqwest::header::HeaderValue;
use serde::{Deserialize, Serialize};

use super::error::ElySkinsError;

/// Environment variable holding the account key.
pub const ELY_COOKIE_ENV: &str = "ELY_COOKIE";
const FILE_NAME: &str = "ely-site.json";

/// Ely.by website session: the value of the site's `identity` cookie.
///
/// It gives full access to the account on the site and is unrelated to the game token
/// returned by [`login`](crate::extra::ely::login). `Debug` does not print it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElySession {
    identity: String,
}

impl fmt::Debug for ElySession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ElySession(<hidden>)")
    }
}

impl ElySession {
    /// Accepts the bare key, `identity=KEY`, or a whole `Cookie` header containing it.
    pub fn parse(input: &str) -> Result<Self, ElySkinsError> {
        let input = input.trim();
        let key = input
            .split(';')
            .find_map(|pair| pair.trim().strip_prefix("identity="))
            .unwrap_or(input)
            .trim();
        let valid = !key.is_empty()
            && key
                .bytes()
                .all(|b| b.is_ascii_graphic() && !matches!(b, b';' | b',' | b'"' | b'\\'));
        if !valid {
            return Err(ElySkinsError::InvalidArgument(
                "the Ely.by key must be the value of the `identity` cookie".into(),
            ));
        }
        Ok(Self {
            identity: key.to_string(),
        })
    }

    pub(super) fn cookie_header(&self) -> Result<HeaderValue, ElySkinsError> {
        let mut value = HeaderValue::from_str(&format!("identity={}", self.identity))
            .map_err(|_| ElySkinsError::InvalidArgument("malformed Ely.by key".into()))?;
        value.set_sensitive(true);
        Ok(value)
    }
}

/// Path of the saved session; `None` uses `auth_path` from the config.
pub fn session_path_at(auth_dir: Option<&Path>) -> Result<PathBuf, ElySkinsError> {
    let dir = match auth_dir {
        Some(dir) => dir.to_path_buf(),
        None => crate::core::config::Paths::load()?.auth_pathbuf(),
    };
    Ok(dir.join(FILE_NAME))
}

/// Save the session, readable only by its owner on Unix.
pub fn save_session_at(
    auth_dir: Option<&Path>,
    session: &ElySession,
) -> Result<PathBuf, ElySkinsError> {
    let path = session_path_at(auth_dir)?;
    musutils::fs::write_atomic_private(&path, serde_json::to_string_pretty(session)?)?;
    Ok(path)
}

pub fn load_session_at(auth_dir: Option<&Path>) -> Result<Option<ElySession>, ElySkinsError> {
    let text = match std::fs::read_to_string(session_path_at(auth_dir)?) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let saved: ElySession = serde_json::from_str(&text)?;
    ElySession::parse(&saved.identity).map(Some)
}

/// Remove the saved session. Returns `false` if there was none.
pub fn delete_session_at(auth_dir: Option<&Path>) -> Result<bool, ElySkinsError> {
    match std::fs::remove_file(session_path_at(auth_dir)?) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Find a session: the explicit key first, then [`ELY_COOKIE_ENV`], then the saved one.
pub fn resolve_session(
    explicit: Option<&str>,
    auth_dir: Option<&Path>,
) -> Result<ElySession, ElySkinsError> {
    if let Some(key) = explicit {
        return ElySession::parse(key);
    }
    if let Ok(key) = std::env::var(ELY_COOKIE_ENV)
        && !key.trim().is_empty()
    {
        return ElySession::parse(&key);
    }
    load_session_at(auth_dir)?.ok_or_else(|| {
        ElySkinsError::NotAuthenticated(format!(
            "import one from a browser, set {ELY_COOKIE_ENV}, or pass the key directly"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_key_pair_and_header() {
        for input in ["abc%3D", " identity=abc%3D\n", "a=b; identity=abc%3D; c=d"] {
            assert_eq!(ElySession::parse(input).unwrap().identity, "abc%3D");
        }
        for input in ["", "identity=", "a=b; c=d", "line\nbreak", "ключ"] {
            assert!(ElySession::parse(input).is_err(), "{input:?}");
        }
    }

    #[test]
    fn debug_hides_the_key() {
        let session = ElySession::parse("secret").unwrap();
        let client = crate::extra::ely::skins::ElySkins::new(session.clone());
        assert!(!format!("{session:?} {client:?}").contains("secret"));
    }
}
