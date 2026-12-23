//! Upgrading the Modrinth mods of an instance.

mod apply;
mod dto;
mod error;
mod plan;

pub use dto::{
    ModUpgrade, NewMod, Problem, SkippedMod, UpgradeEvent, UpgradeOptions, UpgradePlan,
    UpgradeReport,
};
pub use error::UpgradeError;
