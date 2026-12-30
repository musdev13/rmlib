//! Updating and repairing the modpack of an instance.

mod apply;
#[cfg(feature = "curseforge")]
mod curseforge;
mod dto;
mod error;
mod follow;
mod online;
mod plan;
mod record;

pub use dto::{
    KeptFile, KeptReason, PackEvent, PackFileUpdate, PackPlan, PackRepairOptions, PackReport,
    PackStep, PackUpdateOptions, ReplacedFile, ReplacedReason,
};
pub use error::PackError;
#[cfg(feature = "curseforge")]
pub(super) use online::is_later;
pub use online::{PackUpdates, download_pack_version, find_pack_version};
pub use record::FileId;
#[cfg(feature = "curseforge")]
pub(super) use record::{Awaited, PackFile, Place};

use super::{InstanceError, Instances};
#[cfg(feature = "curseforge")]
use crate::extra::curseforge::Print;

fn write(
    archive: &std::path::Path,
    dir: &std::path::Path,
    change: impl FnOnce(&mut record::Record),
) -> Result<(), InstanceError> {
    let write = || {
        let mut record = record::Archive::open(archive)?.record(archive)?;
        change(&mut record);
        record.write(dir)
    };
    write().map_err(|e| match e {
        PackError::Modrinth(e) => e.into(),
        PackError::Instance(e) => e,
        e => InstanceError::Pack(e.to_string()),
    })
}

pub(super) fn write_record(
    archive: &std::path::Path,
    skip: &[String],
    dir: &std::path::Path,
) -> Result<(), InstanceError> {
    write(archive, dir, |record| {
        record.skipped = skip.iter().cloned().collect();
    })
}

#[cfg(feature = "curseforge")]
pub(super) fn write_curseforge_record(
    archive: &std::path::Path,
    resolved: super::curseforge::Resolved,
    dir: &std::path::Path,
    loader: Option<super::Loader>,
) -> Result<(), InstanceError> {
    write(archive, dir, |record| {
        record.files = resolved.files;
        let blocked = resolved.blocked.into_iter();
        record.awaited = blocked.filter_map(|(_, f)| Awaited::of(&f)).collect();
        record.note_mods(dir, loader);
        record.forget_places();
    })
}

#[cfg(feature = "curseforge")]
pub(super) fn installed_print(name: &str, dir: &std::path::Path) -> Result<Print, PackError> {
    let (record, _) = record::Record::read(name, dir)?;
    match record.fingerprint {
        Some(print) => Ok(Print::new(print, &record.sha1)),
        None => Err(PackError::NotOnCurseForge(name.to_string())),
    }
}

impl Instances {
    /// Whether the instance is made of a `.zip` of CurseForge.
    pub fn is_from_curseforge(&self, name: &str) -> bool {
        let instance = self.get(name).ok();
        let record = instance.and_then(|i| record::Record::read(name, &i.dir).ok());
        record.is_some_and(|(record, _)| record.fingerprint.is_some())
    }

    /// The files that the instance still waits for, see [`Instances::plan_pack_repair`].
    pub fn awaited_files(&self, name: &str) -> Vec<FileId> {
        let instance = self.get(name).ok();
        let record = instance.and_then(|i| record::Record::read(name, &i.dir).ok());
        let awaited = record.map(|(record, _)| record.awaited).unwrap_or_default();
        awaited.into_iter().map(|one| one.id).collect()
    }
}
