//! What an import would make, told without writing anything.

use super::prism::Skipped;
use super::store::Loader;
use crate::extra::profiles::InstanceConfig;

/// A file the new instance would get.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PreviewFile {
    /// Inside the game directory, with `/` between the names.
    pub path: String,
    /// Not always given for a downloaded file.
    pub size: Option<u64>,
    /// Downloaded, rather than copied from the source.
    pub download: bool,
    /// A file of a modpack that can be left out.
    pub optional: bool,
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ImportPreview {
    /// The name the import would give if none is chosen. It may be taken.
    pub name: String,
    pub minecraft: String,
    pub loader: Option<(Loader, String)>,
    /// Sorted by path.
    pub files: Vec<PreviewFile>,
    /// What would not be taken over.
    pub skipped: Vec<Skipped>,
    /// Files that only a browser may download, among `files` as well.
    #[cfg(feature = "curseforge")]
    pub blocked: Vec<crate::extra::curseforge::BlockedFile>,
}

impl ImportPreview {
    pub(super) fn new(
        name: String,
        config: InstanceConfig,
        mut files: Vec<PreviewFile>,
        mut skipped: Vec<Skipped>,
    ) -> Self {
        // Its own rml.json is discarded by every import
        files.retain(|file| {
            let own = file.path == crate::extra::profiles::DEFAULT_INSTANCE_FILE;
            if own {
                skipped.push(Skipped::OwnSettings);
            }
            !own
        });
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let loader = Loader::ALL
            .into_iter()
            .find_map(|loader| Some((loader, loader.of(&config).clone()?)));
        Self {
            name,
            minecraft: config.version_id.unwrap_or_default(),
            loader,
            files,
            skipped,
            #[cfg(feature = "curseforge")]
            blocked: Vec::new(),
        }
    }
}
