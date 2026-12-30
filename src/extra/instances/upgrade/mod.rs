//! Upgrading the Modrinth and CurseForge mods, resource packs and shaders of an instance.

mod apply;
#[cfg(feature = "resman-mods")]
mod compat;
#[cfg(feature = "curseforge")]
mod curseforge;
mod dto;
mod error;
#[cfg(feature = "resman-mods")]
pub(super) mod lock;
mod plan;
pub(super) mod references;

#[cfg(feature = "server")]
pub(crate) use apply::{check_unchanged, stage};
pub use dto::{
    ModSource, ModUpgrade, NewMod, OtherLoaderDependency, Problem, SkippedMod, UpgradeEvent,
    UpgradeKind, UpgradeOptions, UpgradePlan, UpgradeReport,
};
pub use error::UpgradeError;
#[cfg(feature = "server")]
pub(crate) use plan::{Site, channel_of, install_plan, upgrade_plan};
