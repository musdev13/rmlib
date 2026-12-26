//! Removing shared files that no installed version or instance needs.
//!
//! The rule is to keep whatever cannot be proven unused: a version or instance that
//! cannot be read refuses the categories it could say something about, only files
//! with the shape and in the place of the launcher's own are ever removed, and a
//! directory that seems to belong to another launcher is left alone. Versions and loader
//! profiles can be in use through `rml run` without any instance, so they go only
//! when asked for. Instances, worlds, accounts, snapshots and a `~/.minecraft` are
//! never touched, and links are never followed below the shared directories.

mod files;
mod plan;
mod proof;
mod references;

use std::fmt;
use std::path::{Path, PathBuf};

use super::error::InstanceError;
use super::store::Instances;
use crate::core::config::Paths;
use crate::core::dir_lock;

pub(super) use files::size as size_of;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum CleanCategory {
    Versions,
    LoaderProfiles,
    Libraries,
    Natives,
    Assets,
    Java,
    Temporary,
}

impl CleanCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            CleanCategory::Versions => "versions",
            CleanCategory::LoaderProfiles => "loader_profiles",
            CleanCategory::Libraries => "libraries",
            CleanCategory::Natives => "natives",
            CleanCategory::Assets => "assets",
            CleanCategory::Java => "java",
            CleanCategory::Temporary => "temporary",
        }
    }
}

impl fmt::Display for CleanCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The shared directories to clean.
#[derive(Debug, Clone)]
pub struct CleanDirs {
    pub versions: PathBuf,
    pub libs: PathBuf,
    pub assets: PathBuf,
    pub runtime: PathBuf,
    /// Saved accounts: never cleaned, and a directory to clean must not overlap it.
    pub auth: PathBuf,
}

impl CleanDirs {
    /// The directories of `paths.json`.
    pub fn load() -> Result<Self, CleanError> {
        let paths = Paths::load().map_err(InstanceError::from)?;
        Ok(Self {
            versions: paths.versions_pathbuf(),
            libs: paths.libs_pathbuf(),
            assets: paths.assets_pathbuf(),
            runtime: paths.runtime_pathbuf(),
            auth: paths.auth_pathbuf(),
        })
    }
}

#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct CleanOptions {
    /// Also remove the versions and loader profiles that no instance uses.
    pub versions: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CleanItem {
    pub category: CleanCategory,
    /// A file, or a directory that goes with everything in it. For a version it is
    /// its directory, of which the JSON and the client are removed.
    pub path: PathBuf,
    pub bytes: u64,
}

#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct CleanPlan {
    pub items: Vec<CleanItem>,
    /// Categories left alone, and why.
    pub refused: Vec<(CleanCategory, String)>,
}

impl CleanPlan {
    pub fn total_bytes(&self) -> u64 {
        self.items.iter().map(|item| item.bytes).sum()
    }
}

#[derive(Debug, Default)]
#[non_exhaustive]
pub struct CleanReport {
    pub removed: Vec<CleanItem>,
    pub failed: Vec<(PathBuf, std::io::Error)>,
    pub refused: Vec<(CleanCategory, String)>,
}

#[derive(Debug)]
#[non_exhaustive]
pub enum CleanError {
    Instance(InstanceError),
    /// Something is being installed, or the directory cannot be locked.
    Busy {
        dir: PathBuf,
        source: std::io::Error,
    },
}

impl fmt::Display for CleanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CleanError::Instance(e) => write!(f, "{e}"),
            CleanError::Busy { dir, source } => write!(
                f,
                "{} is in use by an installation or cannot be locked ({source}); try again later",
                dir.display()
            ),
        }
    }
}

impl std::error::Error for CleanError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CleanError::Instance(e) => Some(e),
            CleanError::Busy { source, .. } => Some(source),
        }
    }
}

impl From<InstanceError> for CleanError {
    fn from(e: InstanceError) -> Self {
        CleanError::Instance(e)
    }
}

/// What [`clean`] would remove. Changes nothing.
pub fn plan_cleanup(
    instances: &Instances,
    dirs: &CleanDirs,
    options: &CleanOptions,
) -> Result<CleanPlan, CleanError> {
    Ok(plan::plan(instances, dirs, options))
}

/// Removes what [`plan_cleanup`] lists, looking again while nothing can be installed.
pub fn clean(
    instances: &Instances,
    dirs: &CleanDirs,
    options: &CleanOptions,
) -> Result<CleanReport, CleanError> {
    let shared = [&dirs.versions, &dirs.libs, &dirs.assets, &dirs.runtime];
    // A directory that does not exist has nothing to clean and must not be created
    let mut existing: Vec<&Path> = shared
        .into_iter()
        .filter(|dir| dir.is_dir())
        .map(PathBuf::as_path)
        .collect();
    existing.sort_unstable();
    existing.dedup();
    let _locks = dir_lock::exclusive(&existing).map_err(|(dir, source)| CleanError::Busy {
        dir: dir.to_path_buf(),
        source,
    })?;
    let plan = plan::plan(instances, dirs, options);
    let mut report = CleanReport {
        refused: plan.refused,
        ..CleanReport::default()
    };
    let mut items = plan.items;
    // Versions go first: should one stay, what it needs must stay too
    items.sort_by_key(|item| item.category);
    for item in items {
        let needed_by_a_version = matches!(
            item.category,
            CleanCategory::Libraries
                | CleanCategory::Natives
                | CleanCategory::Assets
                | CleanCategory::Java
        );
        if needed_by_a_version && !report.failed.is_empty() {
            continue;
        }
        match files::remove(&item, dirs) {
            Ok(()) => report.removed.push(item),
            Err(e) => report.failed.push((item.path, e)),
        }
    }
    Ok(report)
}
