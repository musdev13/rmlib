use std::path::PathBuf;

use serde::Serialize;

use super::super::blocked::BlockedFile;
use super::kind::ReleaseType;

#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct InstallParams {
    pub game_path: Option<PathBuf>,
    /// Wins over `game_path`.
    pub install_dir: Option<PathBuf>,
    pub minecraft_version: Option<String>,
    /// One of these is enough; the first is preferred.
    pub loaders: Vec<String>,
    /// The least stable releases to take.
    pub channel: ReleaseType,
    pub install_required_dependencies: bool,
    pub overwrite: bool,
    /// Where to look for files that only a browser may download.
    pub downloads: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct InstalledFile {
    pub path: PathBuf,
    pub bytes: u64,
    pub sha1: String,
    pub project_id: u32,
    pub file_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct SkippedDependency {
    pub project_id: u32,
    pub title: String,
    pub reason: SkipReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SkipReason {
    ProjectUnresolved,
    NoCompatibleFile,
    UnsupportedContentType,
}

impl SkipReason {
    pub fn as_str(self) -> &'static str {
        match self {
            SkipReason::ProjectUnresolved => "project_unresolved",
            SkipReason::NoCompatibleFile => "no_compatible_file",
            SkipReason::UnsupportedContentType => "unsupported_content_type",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct InstallResult {
    pub installed: Vec<InstalledFile>,
    /// Not installed: only a browser may download them.
    pub blocked: Vec<BlockedFile>,
    pub skipped: Vec<SkippedDependency>,
}
