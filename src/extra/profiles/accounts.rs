//! `accounts.json` of the auth directory: the default account and the offline names.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::dto::ProfileKind;
use super::error::ProfileError;
use super::instance::InstanceConfig;
use super::store::{profile_path_at, resolve_auth_dir, validate_username};

const FILE: &str = "accounts.json";

/// The account of a launch that names none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum DefaultAccount {
    /// An offline player name.
    Offline { username: String },
    /// A saved profile.
    Profile { kind: ProfileKind, username: String },
}

impl DefaultAccount {
    pub fn username(&self) -> &str {
        match self {
            Self::Offline { username } | Self::Profile { username, .. } => username,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Accounts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default: Option<DefaultAccount>,
    #[serde(default)]
    offline: Vec<String>,
    /// Keys of a newer version are kept.
    #[serde(flatten)]
    other: Map<String, Value>,
}

fn path(auth_dir: Option<&Path>) -> Result<PathBuf, ProfileError> {
    Ok(resolve_auth_dir(auth_dir)?.join(FILE))
}

fn read(auth_dir: Option<&Path>) -> Result<Accounts, ProfileError> {
    match std::fs::read(path(auth_dir)?) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Accounts::default()),
        Err(e) => Err(e.into()),
    }
}

fn write(auth_dir: Option<&Path>, accounts: &Accounts) -> Result<(), ProfileError> {
    let text = serde_json::to_string_pretty(accounts)?;
    musutils::fs::write_atomic_private(path(auth_dir)?, text)?;
    Ok(())
}

pub fn default_account_at(auth_dir: Option<&Path>) -> Result<Option<DefaultAccount>, ProfileError> {
    Ok(read(auth_dir)?.default)
}

/// A [`DefaultAccount::Profile`] has to be saved already.
pub fn set_default_account_at(
    auth_dir: Option<&Path>,
    account: &DefaultAccount,
) -> Result<(), ProfileError> {
    validate_username(account.username())?;
    if let DefaultAccount::Profile { kind, username } = account
        && !profile_path_at(auth_dir, *kind, username)?.is_file()
    {
        return Err(ProfileError::NotFound(username.clone()));
    }
    let mut accounts = read(auth_dir)?;
    accounts.default = Some(account.clone());
    write(auth_dir, &accounts)
}

pub fn clear_default_account_at(auth_dir: Option<&Path>) -> Result<(), ProfileError> {
    let mut accounts = read(auth_dir)?;
    if accounts.default.take().is_some() {
        write(auth_dir, &accounts)?;
    }
    Ok(())
}

/// In the order they were added.
pub fn offline_players_at(auth_dir: Option<&Path>) -> Result<Vec<String>, ProfileError> {
    Ok(read(auth_dir)?.offline)
}

/// A name that is stored already stays where it is.
pub fn add_offline_player_at(auth_dir: Option<&Path>, username: &str) -> Result<(), ProfileError> {
    validate_username(username)?;
    let mut accounts = read(auth_dir)?;
    if !accounts.offline.iter().any(|name| name == username) {
        accounts.offline.push(username.to_string());
        write(auth_dir, &accounts)?;
    }
    Ok(())
}

/// Whether the name was stored. A default that is this offline name is cleared.
pub fn remove_offline_player_at(
    auth_dir: Option<&Path>,
    username: &str,
) -> Result<bool, ProfileError> {
    let mut accounts = read(auth_dir)?;
    let before = accounts.offline.len();
    accounts.offline.retain(|name| name != username);
    let removed = accounts.offline.len() < before;
    let was_default = matches!(&accounts.default,
        Some(DefaultAccount::Offline { username: name }) if name == username);
    if was_default {
        accounts.default = None;
    }
    if removed || was_default {
        write(auth_dir, &accounts)?;
    }
    Ok(removed)
}

/// Of a deleted profile. An unreadable file does not stop the deletion.
pub(super) fn forget_profile(
    auth_dir: Option<&Path>,
    kind: ProfileKind,
    username: &str,
) -> Result<(), ProfileError> {
    let Ok(mut accounts) = read(auth_dir) else {
        return Ok(());
    };
    let gone = DefaultAccount::Profile {
        kind,
        username: username.to_string(),
    };
    if accounts.default.as_ref() == Some(&gone) {
        accounts.default = None;
        write(auth_dir, &accounts)?;
    }
    Ok(())
}

pub fn default_account() -> Result<Option<DefaultAccount>, ProfileError> {
    default_account_at(None)
}

pub fn set_default_account(account: &DefaultAccount) -> Result<(), ProfileError> {
    set_default_account_at(None, account)
}

pub fn clear_default_account() -> Result<(), ProfileError> {
    clear_default_account_at(None)
}

pub fn offline_players() -> Result<Vec<String>, ProfileError> {
    offline_players_at(None)
}

pub fn add_offline_player(username: &str) -> Result<(), ProfileError> {
    add_offline_player_at(None, username)
}

pub fn remove_offline_player(username: &str) -> Result<bool, ProfileError> {
    remove_offline_player_at(None, username)
}

impl InstanceConfig {
    /// Takes the account from `default` if these settings name none. Settings that
    /// ask for another kind of account stay as they are.
    pub fn apply_default_account(&mut self, default: &DefaultAccount) {
        if self.username.is_some() {
            return;
        }
        match default {
            DefaultAccount::Offline { username } if self.profile != Some(true) => {
                self.username = Some(username.clone());
            }
            DefaultAccount::Profile { kind, username } => {
                let ely = *kind == ProfileKind::Ely;
                if self.profile != Some(false) && self.ely.is_none_or(|wanted| wanted == ely) {
                    self.username = Some(username.clone());
                    self.profile = Some(true);
                    self.ely = Some(ely);
                }
            }
            DefaultAccount::Offline { .. } => {}
        }
    }
}
