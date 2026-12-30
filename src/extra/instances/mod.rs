//! Named instances: each is a game directory under `instances_path` with its own
//! settings in `rml.json`. Versions, assets, libraries and Java stay shared.
//!
//! Nothing here prints: callers follow progress through callbacks. The loader
//! installers and the Java installer of `core` do report to the terminal.

mod clean;
pub mod crash;
#[cfg(all(feature = "modrinth", feature = "curseforge"))]
mod curseforge;
mod error;
#[cfg(feature = "modrinth")]
mod export;
mod icon;
mod install;
mod launch;
#[cfg(feature = "modrinth")]
mod mrpack;
mod name;
#[cfg(feature = "modrinth")]
mod pack;
mod playtime;
mod preview;
mod prism;
mod rename;
mod settings;
mod shortcut;
pub(crate) mod snapshot;
mod store;
#[cfg(all(
    feature = "modrinth",
    any(
        feature = "resman-mods",
        feature = "resman-resourcepacks",
        feature = "resman-shaders",
        feature = "server"
    )
))]
mod upgrade;
mod world_backup;

pub use clean::{
    CleanCategory, CleanDirs, CleanError, CleanItem, CleanOptions, CleanPlan, CleanReport, clean,
    plan_cleanup,
};
#[cfg(all(feature = "modrinth", feature = "curseforge"))]
pub use curseforge::{
    CurseForgeImport, CurseForgePackUpdates, download_curseforge_pack, find_curseforge_pack,
    is_curseforge_pack,
};
pub use error::InstanceError;
#[cfg(feature = "modrinth")]
pub use export::{ExportError, ExportOptions, ExportReport};
pub use icon::IconChange;
#[cfg(feature = "server")]
pub(crate) use install::{Shared, chosen_java};
pub use launch::{
    LaunchOutput, PlayEvent, PlayOptions, PreparedLaunch, Stop, launch, launch_stoppable,
};
#[cfg(feature = "modrinth")]
pub use mrpack::PackImport;
#[cfg(all(feature = "modrinth", feature = "server"))]
pub(crate) use mrpack::name_neoforge;
pub use name::{sanitize_name, validate_name};
#[cfg(feature = "modrinth")]
pub use pack::{
    FileId, KeptFile, KeptReason, PackError, PackEvent, PackFileUpdate, PackPlan,
    PackRepairOptions, PackReport, PackStep, PackUpdateOptions, PackUpdates, ReplacedFile,
    ReplacedReason, download_pack_version, find_pack_version,
};
pub use playtime::Playtime;
#[cfg(any(feature = "resman-servers", feature = "server"))]
pub(crate) use playtime::running;
pub use preview::{ImportPreview, PreviewFile};
pub use prism::{PrismError, PrismImport, Skipped};
pub use rename::RenameReport;
pub use settings::{LaunchSettings, load_launch_settings};
pub use shortcut::ShortcutError;
pub use snapshot::{
    Change, KEEP_AUTOMATIC, RollbackPlan, RollbackReport, SnapshotError, SnapshotEvent,
    SnapshotInfo, SnapshotKind, Snapshots,
};
#[cfg(feature = "server")]
pub(crate) use store::copy_tree;
#[cfg(all(feature = "server", feature = "modrinth"))]
pub(crate) use store::name_forge;
pub use store::{Instance, Instances, Loader, PackInfo};
#[cfg(all(
    feature = "modrinth",
    any(
        feature = "resman-mods",
        feature = "resman-resourcepacks",
        feature = "resman-shaders",
        feature = "server"
    )
))]
pub use upgrade::{
    ModSource, ModUpgrade, NewMod, OtherLoaderDependency, Problem, SkippedMod, UpgradeError,
    UpgradeEvent, UpgradeKind, UpgradeOptions, UpgradePlan, UpgradeReport,
};
#[cfg(all(feature = "modrinth", feature = "server"))]
pub(crate) use upgrade::{Site, channel_of, check_unchanged, install_plan, stage, upgrade_plan};
