use std::path::{Path, PathBuf};

use rusqlite::OptionalExtension;

use super::{Browser, Found, ImportedSession, open_copy, subdirectories};
use crate::extra::ely::skins::{ElySession, ElySkinsError};

#[cfg(windows)]
const FIREFOX_ROOTS: &[&str] = &["%APPDATA%/Mozilla/Firefox/Profiles"];
#[cfg(windows)]
const FLOORP_ROOTS: &[&str] = &["%APPDATA%/Floorp/Profiles"];
#[cfg(not(windows))]
const FIREFOX_ROOTS: &[&str] = &[
    "~/.mozilla/firefox",
    "~/.config/mozilla/firefox",
    "~/snap/firefox/common/.mozilla/firefox",
    "~/.var/app/org.mozilla.firefox/.mozilla/firefox",
];
#[cfg(not(windows))]
const FLOORP_ROOTS: &[&str] = &[
    "~/.config/floorp",
    "~/.floorp",
    "~/.var/app/one.ablaze.floorp/.floorp",
];

const DATABASE: &str = "cookies.sqlite";

pub(super) fn profiles(browser: Browser) -> Vec<PathBuf> {
    let roots = match browser {
        Browser::Floorp => FLOORP_ROOTS,
        _ => FIREFOX_ROOTS,
    };
    roots
        .iter()
        .flat_map(|root| subdirectories(&super::expand_root(root), |p| p.join(DATABASE).is_file()))
        .collect()
}

pub(super) fn read(browser: Browser, profile: &Path) -> Result<Option<Found>, ElySkinsError> {
    let (_dir, db) = open_copy(&profile.join(DATABASE))?;
    // Containers and private contexts have non-empty originAttributes.
    let row: Option<(String, i64)> = db
        .query_row(
            "SELECT value, lastAccessed FROM moz_cookies
             WHERE name = 'identity' AND host IN ('ely.by', '.ely.by') AND originAttributes = ''
             ORDER BY lastAccessed DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    row.map(|(value, last_access)| {
        Ok(Found {
            imported: ImportedSession {
                session: ElySession::parse(&value)?,
                browser,
                profile: profile.to_path_buf(),
            },
            last_access,
        })
    })
    .transpose()
}
