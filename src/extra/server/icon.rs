//! The chosen icon of a server, stored as `icon` in `rml-server.json`, and its
//! copy as `server-icon.png`, which players see in their server list.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use sha1::{Digest, Sha1};

use super::error::ServerError;
use super::store::{CONFIG_FILE, Servers};
use crate::core::icons;

const KEY: &str = "icon";
/// The hash of the `server-icon.png` that was written here.
const HASH_KEY: &str = "icon_sha1";
const PICTURE: &str = "server-icon.png";

/// What [`Servers::set_icon`] did with `server-icon.png`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ServerIcon {
    /// The chosen icon is now what players see.
    Copied,
    /// There is a file that was not written by rml: it was not touched.
    KeptOwn,
    /// The game takes only a 64x64 PNG: the chosen icon was not copied, and an
    /// earlier copy was removed.
    WrongSize,
    /// No icon, or [`icons::UNKNOWN`]: there is no copy.
    NothingToCopy,
}

fn read(dir: &Path) -> Result<Map<String, Value>, ServerError> {
    let path = dir.join(CONFIG_FILE);
    let text = std::fs::read_to_string(&path).map_err(ServerError::io(&path))?;
    serde_json::from_str(&text).map_err(|source| ServerError::Json { path, source })
}

fn write(dir: &Path, object: &Map<String, Value>) -> Result<(), ServerError> {
    let path = dir.join(CONFIG_FILE);
    let text = serde_json::to_string_pretty(object).map_err(|source| ServerError::Json {
        path: path.clone(),
        source,
    })?;
    musutils::fs::write_atomic(&path, text).map_err(ServerError::io(&path))
}

fn icon_of(object: &Map<String, Value>) -> Result<Option<String>, ServerError> {
    match object.get(KEY) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_str()
            .filter(|name| icons::is_icon_name(name))
            .map(|name| Some(name.to_string()))
            .ok_or_else(|| {
                ServerError::InvalidSettings(format!(
                    "{KEY} in {CONFIG_FILE} must be the name of an icon"
                ))
            }),
    }
}

fn hash(bytes: &[u8]) -> String {
    Sha1::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The signature and the width and height of `IHDR`, which comes first.
fn is_64x64_png(bytes: &[u8]) -> bool {
    bytes.len() >= 24
        && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        && &bytes[12..16] == b"IHDR"
        && bytes[16..24] == [0, 0, 0, 64, 0, 0, 0, 64]
}

/// What is at `server-icon.png`.
#[derive(PartialEq)]
enum Present {
    Nothing,
    Ours,
    Users,
}

fn present(path: &Path, written: Option<&str>) -> Result<Present, ServerError> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Present::Nothing),
        Err(e) => Err(ServerError::io(path)(e)),
        // A link is never ours, and is not followed
        Ok(metadata) if !metadata.is_file() => Ok(Present::Users),
        Ok(_) => {
            let bytes = std::fs::read(path).map_err(ServerError::io(path))?;
            Ok(if written == Some(hash(&bytes).as_str()) {
                Present::Ours
            } else {
                Present::Users
            })
        }
    }
}

impl Servers {
    /// The name of the chosen icon; its file may be gone.
    pub fn icon(&self, name: &str) -> Result<Option<String>, ServerError> {
        icon_of(&read(&self.get(name)?.dir)?)
    }

    /// The picture of the server: the chosen icon, else its `server-icon.png`, else
    /// [`icons::UNKNOWN`]; `None` if there is none of them. An invalid stored
    /// name counts as none.
    pub fn icon_path(&self, name: &str) -> Result<Option<PathBuf>, ServerError> {
        let dir = self.get(name)?.dir;
        let chosen = icon_of(&read(&dir)?).unwrap_or_default();
        Ok(icons::resolve(chosen.as_deref(), Some(&dir.join(PICTURE))))
    }

    /// Chooses an icon of [`icons::icons_dir`], or none, and keeps `server-icon.png`
    /// in step unless the user put their own there.
    pub fn set_icon(&self, name: &str, icon: Option<&str>) -> Result<ServerIcon, ServerError> {
        let source = match icon {
            Some(icon) => Some(icons::find(icon).ok_or_else(|| {
                ServerError::InvalidSettings(format!(
                    "no icon {icon:?} in {}",
                    icons::icons_dir().display()
                ))
            })?),
            None => None,
        };
        let dir = self.get(name)?.dir;
        let mut object = read(&dir)?;
        let target = dir.join(PICTURE);
        let old = object.remove(HASH_KEY);
        let present = present(&target, old.as_ref().and_then(Value::as_str))?;
        match icon {
            Some(icon) => object.insert(KEY.into(), icon.into()),
            None => object.remove(KEY),
        };

        let mut outcome = ServerIcon::NothingToCopy;
        let mut copy = None;
        if present == Present::Users {
            outcome = ServerIcon::KeptOwn;
        } else if let Some(source) = source.filter(|_| icon != Some(icons::UNKNOWN)) {
            let bytes = std::fs::read(&source).map_err(ServerError::io(&source))?;
            if is_64x64_png(&bytes) {
                outcome = ServerIcon::Copied;
                copy = Some(bytes);
            } else {
                outcome = ServerIcon::WrongSize;
            }
        }

        let Some(bytes) = copy else {
            if present == Present::Ours {
                std::fs::remove_file(&target).map_err(ServerError::io(&target))?;
            }
            write(&dir, &object)?;
            return Ok(outcome);
        };
        // The hash first: a copy without it would pass for the user's
        object.insert(HASH_KEY.into(), hash(&bytes).into());
        write(&dir, &object)?;
        if let Err(e) = musutils::fs::write_atomic(&target, bytes) {
            // The old copy stays ours
            match old {
                Some(old) => object.insert(HASH_KEY.into(), old),
                None => object.remove(HASH_KEY),
            };
            write(&dir, &object)?;
            return Err(ServerError::io(&target)(e));
        }
        Ok(outcome)
    }
}
