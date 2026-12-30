use std::path::{Path, PathBuf};

use musutils::fs::config::ConfigError;

use super::dto::MsTokens;
use super::error::AuthError;
use crate::core::secret;

const FILE_NAME: &str = "ms.json";

pub(crate) fn default_auth_dir() -> Result<PathBuf, ConfigError> {
    let paths = crate::core::config::Paths::load()?;
    Ok(paths.auth_pathbuf())
}

fn resolve_dir(dir: Option<&Path>) -> Result<PathBuf, AuthError> {
    match dir {
        Some(p) => Ok(musutils::fs::expand(p)),
        None => Ok(default_auth_dir()?),
    }
}

pub fn tokens_file_at(dir: Option<&Path>) -> Result<PathBuf, AuthError> {
    Ok(resolve_dir(dir)?.join(FILE_NAME))
}

pub fn save_tokens_at(dir: Option<&Path>, tokens: &MsTokens) -> Result<(), AuthError> {
    Ok(secret::write(&tokens_file_at(dir)?, tokens)?)
}

pub fn load_tokens_at(dir: Option<&Path>) -> Result<Option<MsTokens>, AuthError> {
    Ok(secret::read(&tokens_file_at(dir)?)?)
}

pub fn clear_tokens_at(dir: Option<&Path>) -> Result<(), AuthError> {
    secret::remove(&tokens_file_at(dir)?)?;
    Ok(())
}

pub fn save_tokens(tokens: &MsTokens) -> Result<(), AuthError> {
    save_tokens_at(None, tokens)
}

pub fn load_tokens() -> Result<Option<MsTokens>, AuthError> {
    load_tokens_at(None)
}

pub fn clear_tokens() -> Result<(), AuthError> {
    clear_tokens_at(None)
}

pub fn tokens_file() -> Result<PathBuf, AuthError> {
    tokens_file_at(None)
}
