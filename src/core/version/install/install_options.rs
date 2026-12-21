use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOptions {
    pub version_id: Option<String>,
    // Used only if version_id is None
    pub json_path: Option<PathBuf>,
    pub versions_path: Option<PathBuf>,
    pub libs_path: Option<PathBuf>,
    pub assets_path: Option<PathBuf>,
    // Skip files that already exist; only the client JAR is also checked by its hash
    pub soft: bool,
    pub iclient: bool,
    pub ilibs: bool,
    pub iassets: bool,
    pub ijava: bool,
    // None uses runtime_path from paths.json
    pub runtime_path: Option<PathBuf>,
    pub alibs: usize,
    pub aassets: usize,
}

impl Default for InstallOptions {
    // Same defaults as rmlib_version_install
    fn default() -> Self {
        Self {
            version_id: None,
            json_path: None,
            versions_path: None,
            libs_path: None,
            assets_path: None,
            soft: true,
            iclient: true,
            ilibs: true,
            iassets: true,
            ijava: true,
            runtime_path: None,
            alibs: 150,
            aassets: 350,
        }
    }
}
