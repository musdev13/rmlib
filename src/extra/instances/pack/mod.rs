//! Updating and repairing the modpack of an instance.

mod apply;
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
pub use online::{PackUpdates, download_pack_version, find_pack_version};

pub(super) fn write_record(
    archive: &std::path::Path,
    skip: &[String],
    dir: &std::path::Path,
) -> Result<(), PackError> {
    let mut record = record::Archive::open(archive)?.record(archive)?;
    record.skipped = skip.iter().cloned().collect();
    record.write(dir)
}
