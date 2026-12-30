//! Choosing the credentials of a launch: saved profile, explicit values or defaults.

use std::fmt;
use std::path::{Path, PathBuf};

use super::dto::{Profile, ProfileKind};
use super::error::ProfileError;
use super::refresh::refresh_profile_at;
use super::store::{load_profile_at, profile_path_at};
use crate::core::secret::is_encrypted;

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
    /// Nothing on this computer can encrypt the profile, so its file is open.
    NotEncrypted { username: String },
}

impl fmt::Display for AccountWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AccountWarning::LoadFailed { username, error } => {
                write!(f, "failed to load profile for {username}: {error}")
            }
            AccountWarning::RefreshFailed {
                error: error @ ProfileError::SignInAgain(_),
                ..
            } => write!(f, "{error}; playing on servers will not work"),
            AccountWarning::RefreshFailed { username, error } => write!(
                f,
                "failed to refresh profile for {username}: {error}; using the saved token"
            ),
            AccountWarning::NotEncrypted { username } => {
                write!(
                    f,
                    "the saved login of {username} is not encrypted: anyone who copies its file \
                     can use it"
                )?;
                if cfg!(target_os = "linux") {
                    write!(
                        f,
                        "; a password store such as GNOME Keyring or KWallet protects it"
                    )?;
                }
                Ok(())
            }
        }
    }
}

/// Loads a saved profile. With `refresh`, a token about to expire is renewed,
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
    let profile = if refresh {
        match refresh_profile_at(auth_dir, kind, username).await {
            Ok(fresh) => fresh,
            Err(error) => {
                on_warning(AccountWarning::RefreshFailed {
                    username: username.to_string(),
                    error,
                });
                saved
            }
        }
    } else {
        saved
    };
    let open = |path: PathBuf| matches!(is_encrypted(&path), Ok(false));
    if profile_path_at(auth_dir, kind, username).is_ok_and(open) {
        on_warning(AccountWarning::NotEncrypted {
            username: username.to_string(),
        });
    }
    Some(profile)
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
