//! Giving an instance another name.

use std::path::{Path, PathBuf};

use super::error::InstanceError;
use super::shortcut::{ShortcutError, folders};
use super::store::{Instance, Instances, write_config};

/// What [`Instances::rename`] did.
#[derive(Debug)]
#[non_exhaustive]
pub struct RenameReport {
    pub instance: Instance,
    /// The shortcuts that now start the new name.
    pub shortcuts: Vec<PathBuf>,
    /// Why a shortcut was not renewed; the instance is renamed nevertheless.
    pub shortcut_error: Option<ShortcutError>,
}

impl Instances {
    /// Renames an instance. Everything in it, such as playtime and snapshots, moves
    /// with the directory; paths of its settings that lead into it follow, and its
    /// shortcuts are renewed. Refused while the game runs or a snapshot operation
    /// is in progress. A change of case only is allowed.
    pub fn rename(&self, name: &str, new_name: &str) -> Result<RenameReport, InstanceError> {
        let instance = self.get(name)?;
        let target = self.dir(new_name)?;
        self.check_free_except(new_name, name)?;
        if super::playtime::running(&instance.dir) {
            return Err(InstanceError::Running(name.to_string()));
        }
        // Keeps a snapshot, a rollback or an upgrade from working in a moving directory
        let snapshots = self.snapshots(name).map_err(snapshot_error)?;
        let locked = snapshots.lock().map_err(snapshot_error)?;
        // Windows does not rename a directory with an open file in it
        #[cfg(windows)]
        drop(locked);
        crate::core::rename::rename_dir(&instance.dir, &target)
            .map_err(InstanceError::io(&instance.dir))?;
        #[cfg(not(windows))]
        drop(locked);

        let mut config = instance.config.clone();
        for path in [
            &mut config.versions,
            &mut config.assets,
            &mut config.libs,
            &mut config.game_path,
            &mut config.spawn_path,
            &mut config.java,
            &mut config.auth_path,
        ]
        .into_iter()
        .flatten()
        {
            move_path(path, &instance.dir, &target);
        }
        if config != instance.config
            && let Err(e) = write_config(&target, &config, instance.pack.as_ref())
        {
            let _ = crate::core::rename::rename_dir(&target, &instance.dir);
            return Err(e);
        }
        let renamed = self.get(new_name)?;
        let icon = self.icon_path(new_name)?;
        let (shortcuts, shortcut_error) = super::shortcut::rename(
            &folders(),
            (name, &instance.dir),
            (new_name, &renamed.dir),
            icon.as_deref(),
        );
        Ok(RenameReport {
            instance: renamed,
            shortcuts,
            shortcut_error,
        })
    }
}

fn snapshot_error(e: super::snapshot::SnapshotError) -> InstanceError {
    match e {
        super::snapshot::SnapshotError::Instance(e) => e,
        e => InstanceError::InvalidSettings(e.to_string()),
    }
}

/// An absolute path, or one in the home directory, that leads into `from` leads
/// into `to`. Relative ones start at the instance already.
fn move_path(path: &mut PathBuf, from: &Path, to: &Path) {
    if (path.is_absolute() || path.starts_with("~"))
        && let Ok(inside) = musutils::fs::expand(&*path).strip_prefix(from)
    {
        *path = to.join(inside);
    }
}
