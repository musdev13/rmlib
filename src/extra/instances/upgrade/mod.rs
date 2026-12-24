//! Upgrading the Modrinth mods, resource packs and shaders of an instance.

mod apply;
mod dto;
mod error;
#[cfg(feature = "resman-mods")]
mod lock;
mod plan;
mod references;

pub use dto::{
    ModUpgrade, NewMod, OtherLoaderDependency, Problem, SkippedMod, UpgradeEvent, UpgradeKind,
    UpgradeOptions, UpgradePlan, UpgradeReport,
};
pub use error::UpgradeError;
