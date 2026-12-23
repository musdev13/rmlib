//! Import of the Ely.by session from browsers installed on this computer.
//!
//! Only the `identity` cookie of `ely.by` is read; browser files are copied to a private
//! temporary directory first and never modified.

mod chrome;
mod firefox;

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::error::ElySkinsError;
use super::session::ElySession;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Browser {
    /// Firefox and Floorp first, then Chrome and Chromium.
    #[default]
    Auto,
    Firefox,
    Floorp,
    Chrome,
    Chromium,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportedSession {
    /// Kept out of serialized output on purpose.
    #[serde(skip)]
    pub session: ElySession,
    pub browser: Browser,
    pub profile: PathBuf,
}

struct Found {
    imported: ImportedSession,
    /// Unix microseconds.
    last_access: i64,
}

/// Read the session from a browser, preferring the most recently used profile.
///
/// `profile` is the directory holding the cookie database and needs an explicit browser.
/// The session is neither checked against the site nor saved.
pub async fn import_session(
    browser: Browser,
    profile: Option<&Path>,
) -> Result<ImportedSession, ElySkinsError> {
    if profile.is_some() && browser == Browser::Auto {
        return Err(ElySkinsError::InvalidArgument(
            "choose the browser the profile belongs to".into(),
        ));
    }
    let browsers: &[Browser] = match browser {
        Browser::Auto => &[
            Browser::Firefox,
            Browser::Floorp,
            Browser::Chrome,
            Browser::Chromium,
        ],
        _ => &[browser],
    };
    let mut newest: Option<Found> = None;
    let mut first_error = None;
    for &browser in browsers {
        let chrome = matches!(browser, Browser::Chrome | Browser::Chromium);
        if chrome && newest.is_some() {
            break; // Do not ask the system keyring for a password without need.
        }
        let profiles = match profile {
            Some(profile) => vec![profile.to_path_buf()],
            None if chrome => chrome::profiles(browser),
            None => firefox::profiles(browser),
        };
        for profile in profiles {
            let found = if chrome {
                chrome::read(browser, &profile).await
            } else {
                firefox::read(browser, &profile)
            };
            match found {
                Ok(Some(found)) => {
                    if newest
                        .as_ref()
                        .is_none_or(|n| found.last_access > n.last_access)
                    {
                        newest = Some(found);
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    first_error.get_or_insert(e);
                }
            }
        }
    }
    if let Some(found) = newest {
        return Ok(found.imported);
    }
    Err(first_error.unwrap_or_else(|| {
        ElySkinsError::Browser(
            "no Ely.by session found; sign in at https://ely.by in the browser first".into(),
        )
    }))
}

/// Subdirectories of `root` that satisfy `accept`.
fn subdirectories(root: &Path, accept: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| accept(path))
        .collect();
    found.sort();
    found
}

/// Open a private copy of a database, so that a running browser is not disturbed.
/// The copy lives as long as the returned directory.
fn open_copy(database: &Path) -> Result<(tempfile::TempDir, Connection), ElySkinsError> {
    let dir = tempfile::tempdir()?;
    let copy = dir.path().join("cookies.sqlite");
    std::fs::copy(database, &copy).map_err(|e| {
        ElySkinsError::Browser(format!(
            "cannot read {} ({e}); close the browser and try again",
            database.display()
        ))
    })?;
    // Recent changes may still be in the write-ahead log.
    let mut wal = database.as_os_str().to_owned();
    wal.push("-wal");
    if Path::new(&wal).is_file() {
        std::fs::copy(&wal, dir.path().join("cookies.sqlite-wal"))?;
    }
    let connection = Connection::open(copy)?;
    Ok((dir, connection))
}

/// Expand `~` and, on Windows, a leading `%VARIABLE%`.
fn expand_root(root: &str) -> PathBuf {
    if let Some((variable, rest)) = root.strip_prefix('%').and_then(|r| r.split_once("%/")) {
        return std::env::var_os(variable)
            .map(|base| PathBuf::from(base).join(rest))
            .unwrap_or_default();
    }
    musutils::fs::expand(root)
}
