use std::path::PathBuf;

/// What a plugin says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[non_exhaustive]
pub struct PluginInfo {
    pub path: PathBuf,
    pub file: String,
    pub enabled: bool,
    /// The file name without `.jar` and `.disabled` if the plugin names none.
    pub name: String,
    pub version: Option<String>,
    pub description: Option<String>,
    pub authors: Vec<String>,
    pub website: Option<String>,
    pub api_version: Option<String>,
    /// Plugins it does not start without.
    pub depend: Vec<String>,
    pub soft_depend: Vec<String>,
    pub folia_supported: bool,
}
