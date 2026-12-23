//! Choosing the credentials of a launch: saved profile, explicit values or defaults.

use std::fmt;
use std::path::Path;

use super::dto::{Profile, ProfileKind};
use super::error::ProfileError;
use super::refresh::refresh_ms_profile_at;
use super::store::load_profile_at;

pub const DEFAULT_USERNAME: &str = "MusPlayer";
const DEFAULT_UUID: &str = "00000000-0000-0000-0000-000000000000";

/// A problem that did not stop [`find_profile`].
#[derive(Debug)]
pub enum AccountWarning {
    /// The profile file cannot be read; it counts as missing.
    LoadFailed {
        username: String,
        error: ProfileError,
    },
    /// The saved token is used.
    RefreshFailed {
        username: String,
        error: ProfileError,
    },
}

impl fmt::Display for AccountWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AccountWarning::LoadFailed { username, error } => {
                write!(f, "failed to load profile for {username}: {error}")
            }
            AccountWarning::RefreshFailed { username, error } => write!(
                f,
                "failed to refresh profile for {username}: {error}; using the saved token"
            ),
        }
    }
}

/// Loads a saved profile. With `refresh`, a Microsoft token about to expire is renewed,
/// which needs the network only in that case.
pub async fn find_profile(
    auth_dir: Option<&Path>,
    kind: ProfileKind,
    username: &str,
    refresh: bool,
    mut on_warning: impl FnMut(AccountWarning),
) -> Option<Profile> {
    let saved = match load_profile_at(auth_dir, kind, username) {
        Ok(profile) => profile?,
        Err(error) => {
            on_warning(AccountWarning::LoadFailed {
                username: username.to_string(),
                error,
            });
            return None;
        }
    };
    if !refresh || kind != ProfileKind::Ms {
        return Some(saved);
    }
    match refresh_ms_profile_at(auth_dir, username).await {
        Ok(fresh) => Some(fresh),
        Err(error) => {
            on_warning(AccountWarning::RefreshFailed {
                username: username.to_string(),
                error,
            });
            Some(saved)
        }
    }
}

/// The player values of a launch.
#[derive(Clone, PartialEq, Eq)]
pub struct Account {
    pub username: String,
    pub uuid: String,
    pub token: String,
    pub xuid: String,
    /// Set when the values came from a saved profile.
    pub profile_name: Option<String>,
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account")
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

impl Account {
    /// An explicit value wins over the profile, the profile over the offline default.
    pub fn resolve(
        username: Option<String>,
        uuid: Option<String>,
        token: Option<String>,
        xuid: Option<String>,
        profile: Option<&Profile>,
    ) -> Self {
        let username = username
            .or_else(|| profile.map(|p| p.username.clone()))
            .unwrap_or_else(|| DEFAULT_USERNAME.to_string());
        Self {
            profile_name: profile.map(|_| username.clone()),
            username,
            uuid: uuid
                .or_else(|| profile.and_then(|p| p.uuid.clone()))
                .unwrap_or_else(|| DEFAULT_UUID.to_string()),
            token: token
                .or_else(|| profile.map(|p| p.access_token.clone()))
                .unwrap_or_else(|| "null".to_string()),
            xuid: xuid
                .or_else(|| profile.and_then(|p| p.xuid.clone()))
                .unwrap_or_else(|| "noxuid".to_string()),
        }
    }
}
