//! Swapping files of `mods` or `plugins`. The replaced ones go to `rml-host/replaced`;
//! until all is in place, `rml-host/content.json` says how to undo it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use super::error::ServerError;
use super::state::{STATE_DIR, read_json};
use super::store::Servers;

const JOURNAL: &str = "content.json";
const REPLACED: &str = "replaced";
/// The replaced files of the change that is being made.
const PENDING: &str = "replaced.new";

#[derive(Serialize, Deserialize)]
struct Journal {
    /// `mods` or `plugins`.
    dir: String,
    /// The files that are moved away.
    old: Vec<String>,
    /// The files that come, with their SHA-1: nothing else is removed by an undo.
    new: Vec<(String, String)>,
}

/// A downloaded and verified file.
#[cfg(feature = "modrinth")]
pub(super) struct NewFile {
    pub name: String,
    pub sha1: String,
    pub staged: PathBuf,
}

fn sha1_of(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let digest = Sha1::digest(bytes);
    Some(digest.iter().map(|b| format!("{b:02x}")).collect())
}

fn remove_dir(path: &Path) -> Result<(), ServerError> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(ServerError::io(path)(e)),
        _ => Ok(()),
    }
}

/// Keeps what the last change replaced, instead of what an earlier one did. Gives
/// where it is.
fn keep(state: &Path) -> Option<PathBuf> {
    let (pending, replaced) = (state.join(PENDING), state.join(REPLACED));
    // Empty if nothing was replaced: the earlier files stay
    if std::fs::remove_dir(&pending).is_ok() || !pending.is_dir() {
        return None;
    }
    let moved = remove_dir(&replaced).is_ok() && std::fs::rename(&pending, &replaced).is_ok();
    Some(if moved { replaced } else { pending })
}

/// Undoes a change that was not finished. Only while the server is held stopped.
pub(super) fn recover(server: &Path) -> Result<(), ServerError> {
    let state = server.join(STATE_DIR);
    let path = state.join(JOURNAL);
    if !path.exists() {
        keep(&state);
        return Ok(());
    }
    let safe = crate::core::safe_name;
    let journal: Journal = read_json(&path)
        .filter(|j: &Journal| {
            matches!(j.dir.as_str(), "mods" | "plugins")
                && j.old.iter().all(|name| safe(name))
                && j.new.iter().all(|(name, _)| safe(name))
        })
        .ok_or_else(|| {
            ServerError::InvalidSettings(format!("{} cannot be read", path.display()))
        })?;
    let dir = server.join(&journal.dir);
    for (name, sha1) in &journal.new {
        // One with an old name is replaced by the old file below, if that was moved
        let file = dir.join(name);
        if !journal.old.contains(name) && sha1_of(&file).as_ref() == Some(sha1) {
            std::fs::remove_file(&file).map_err(ServerError::io(&file))?;
        }
    }
    for name in &journal.old {
        let kept = state.join(PENDING).join(name);
        if kept.exists() {
            let file = dir.join(name);
            let installed = journal.new.iter().find(|(new, _)| new == name);
            // Put there since by the user: it stays beside the old one
            if file.symlink_metadata().is_ok() && sha1_of(&file).as_ref() != installed.map(|n| &n.1)
            {
                let aside = (1..)
                    .map(|n| dir.join(format!("{name}.kept.{n}")))
                    .find(|path| path.symlink_metadata().is_err())
                    .unwrap_or_else(|| dir.join(format!("{name}.kept")));
                std::fs::rename(&file, &aside).map_err(ServerError::io(&aside))?;
            }
            std::fs::rename(&kept, &file).map_err(ServerError::io(&file))?;
        }
    }
    std::fs::remove_file(&path).map_err(ServerError::io(&path))?;
    remove_dir(&state.join(PENDING))
}

/// Moves `old` out of `<server>/<dir>` and `new` into it; a failure undoes all of it.
/// Gives where the old files are.
#[cfg(feature = "modrinth")]
pub(super) fn swap(
    server: &Path,
    dir: &str,
    old: &[String],
    new: &[NewFile],
    on_install: &dyn Fn(&str),
) -> Result<Option<PathBuf>, ServerError> {
    use crate::extra::instances::UpgradeError;

    // `recover` would not take them back
    let names = old.iter().chain(new.iter().map(|f| &f.name));
    if let Some(name) = names.into_iter().find(|name| !crate::core::safe_name(name)) {
        return Err(ServerError::Refused(format!(
            "{name:?} cannot be replaced: rename it first"
        )));
    }
    let state = server.join(STATE_DIR);
    let (target, pending) = (server.join(dir), state.join(PENDING));
    remove_dir(&pending)?;
    for path in [&target, &pending] {
        std::fs::create_dir_all(path).map_err(ServerError::io(path))?;
    }
    let journal = Journal {
        dir: dir.to_string(),
        old: old.to_vec(),
        new: new
            .iter()
            .map(|f| (f.name.clone(), f.sha1.clone()))
            .collect(),
    };
    let path = state.join(JOURNAL);
    super::state::write_json(&path, &journal).map_err(ServerError::io(&path))?;
    let move_file = |from: PathBuf, to: PathBuf| {
        std::fs::rename(&from, &to).map_err(|source| UpgradeError::Io { path: to, source })
    };
    let moved = (|| {
        for name in old {
            move_file(target.join(name), pending.join(name))?;
        }
        for file in new {
            on_install(&file.name);
            move_file(file.staged.clone(), target.join(&file.name))?;
        }
        // Without it the change is done
        std::fs::remove_file(&path).map_err(|source| UpgradeError::Io {
            path: path.clone(),
            source,
        })
    })();
    match moved {
        Ok(()) => Ok(keep(&state)),
        Err(cause) => {
            recover(server)?;
            Err(UpgradeError::RolledBack(Box::new(cause)).into())
        }
    }
}

impl Servers {
    /// Undoes a change of mods or plugins of a stopped server that was killed midway;
    /// whether there was one. Starting the server or another operation on its files
    /// does the same.
    pub fn recover_content(&self, name: &str) -> Result<bool, ServerError> {
        let server = self.get(name)?;
        let interrupted = content_interrupted(&server.dir);
        if interrupted {
            drop(self.stopped(&server)?);
        }
        Ok(interrupted)
    }
}

pub(super) fn content_interrupted(server: &Path) -> bool {
    server.join(STATE_DIR).join(JOURNAL).exists()
}
