//! The setting "back up worlds before launch", stored as `world_backup_keep` in
//! `rml.json`.

use std::path::Path;

use serde_json::{Map, Value};

use super::error::InstanceError;
use super::store::Instances;
use crate::extra::profiles::DEFAULT_INSTANCE_FILE;
#[cfg(feature = "resman-worlds")]
use crate::extra::resman::worlds::{BackupInfo, BackupOptions, BackupReason, Recovery, Worlds};

const KEY: &str = "world_backup_keep";

fn read(dir: &Path) -> Result<Map<String, Value>, InstanceError> {
    let path = dir.join(DEFAULT_INSTANCE_FILE);
    let text = std::fs::read_to_string(&path).map_err(InstanceError::io(&path))?;
    serde_json::from_str(&text).map_err(|source| InstanceError::Json { path, source })
}

fn keep_of(object: &Map<String, Value>) -> Result<Option<u32>, InstanceError> {
    match object.get(KEY) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
            .map(Some)
            .ok_or_else(|| {
                InstanceError::InvalidSettings(format!("{KEY} in rml.json must be 1 or more"))
            }),
    }
}

impl Instances {
    /// How many backups made before a launch are kept per world; `None` if the
    /// instance does not back up its worlds.
    pub fn world_backup_keep(&self, name: &str) -> Result<Option<u32>, InstanceError> {
        keep_of(&read(&self.get(name)?.dir)?)
    }

    /// Turns the backup of worlds before a launch on, keeping `keep` of them, or off.
    pub fn set_world_backup_keep(
        &self,
        name: &str,
        keep: Option<u32>,
    ) -> Result<(), InstanceError> {
        if keep == Some(0) {
            return Err(InstanceError::InvalidSettings(
                "at least one backup must be kept".into(),
            ));
        }
        let dir = self.get(name)?.dir;
        let path = dir.join(DEFAULT_INSTANCE_FILE);
        let mut object = read(&dir)?;
        match keep {
            Some(keep) => object.insert(KEY.into(), keep.into()),
            None => object.remove(KEY),
        };
        let text = serde_json::to_string_pretty(&object).map_err(|source| InstanceError::Json {
            path: path.clone(),
            source,
        })?;
        musutils::fs::write_atomic(&path, text).map_err(InstanceError::io(&path))
    }
}

/// The `world_backup_keep` of a game directory; one without rml.json has no settings.
fn keep_in(game_dir: &Path) -> Result<Option<u32>, InstanceError> {
    if !game_dir.join(DEFAULT_INSTANCE_FILE).is_file() {
        return Ok(None);
    }
    keep_of(&read(game_dir)?)
}

/// A build without world backups must not start a game that asks for them.
#[cfg(not(feature = "resman-worlds"))]
pub(super) fn check_supported(game_dir: &Path) -> Result<(), InstanceError> {
    if keep_in(game_dir)?.is_some() {
        return Err(InstanceError::InvalidSettings(format!(
            "{KEY} is set in rml.json, but this build cannot back up worlds (feature resman-worlds): use a build with it or turn the setting off"
        )));
    }
    Ok(())
}

/// Backs up the changed worlds of `game_dir`, if its `rml.json` asks for that.
#[cfg(feature = "resman-worlds")]
pub(super) fn before_launch(
    game_dir: &Path,
    mut made: impl FnMut(&BackupInfo),
    mut recovered: impl FnMut(&Recovery),
) -> Result<(), InstanceError> {
    // Whatever the settings: a killed restore may have left a world out of place
    let recovery = Worlds::at(game_dir).recover();
    if !recovery.is_empty() {
        recovered(&recovery);
    }
    let Some(keep) = keep_in(game_dir)? else {
        return Ok(());
    };
    let worlds = Worlds::at(game_dir);
    let options = BackupOptions {
        force: false,
        reason: BackupReason::Launch,
    };
    for world in worlds.names().map_err(InstanceError::WorldBackup)? {
        let backup = worlds
            .backup_if_changed(&world, &options)
            .map_err(InstanceError::WorldBackup)?;
        if let Some(backup) = backup {
            made(&backup);
            worlds
                .rotate(&world, keep, Some(BackupReason::Launch))
                .map_err(InstanceError::WorldBackup)?;
        }
    }
    Ok(())
}
