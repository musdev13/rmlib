use std::path::{Path, PathBuf};

use serde::Serialize;

use super::downloads::find_downloaded;
use super::dto::{Project, ProjectFile};
use super::error::CurseForgeError;

/// A file whose author lets only a browser download it. The player gets it from `page`,
/// and [`find_downloaded`] finds it by its hash.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct BlockedFile {
    pub project_id: u32,
    pub file_id: u32,
    pub title: String,
    pub file_name: String,
    pub page: String,
    pub sha1: String,
    pub size: u64,
}

impl BlockedFile {
    /// Fails for a file without a SHA-1: it could not be told from others.
    pub fn of(project: &Project, file: &ProjectFile) -> Result<Self, CurseForgeError> {
        Ok(Self {
            project_id: project.id,
            file_id: file.id,
            title: project.name.clone(),
            file_name: file.file_name.clone(),
            page: project.file_page(file.id),
            sha1: checked_sha1(file)?,
            size: file.file_length,
        })
    }

    /// The file in this folder, under any name.
    pub fn find_in(&self, dir: &Path) -> std::io::Result<Option<PathBuf>> {
        let found = find_downloaded(dir, std::slice::from_ref(self))?;
        Ok(found.into_iter().next().flatten())
    }
}

pub(crate) fn checked_sha1(file: &ProjectFile) -> Result<String, CurseForgeError> {
    file.sha1().ok_or_else(|| {
        CurseForgeError::InvalidResponse(format!("{:?} has no SHA-1 to check it", file.file_name))
    })
}
