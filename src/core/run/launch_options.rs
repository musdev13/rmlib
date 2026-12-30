#[derive(Clone, PartialEq)]
pub struct LaunchOptions {
    pub version_id: String,
    pub fabric_version: Option<String>,
    pub quilt_version: Option<String>,
    pub neoforge_version: Option<String>,
    pub forge_version: Option<String>,
    pub ram_count: String,
    pub username: String,
    /// Saved profile selector, when launch credentials came from a profile.
    pub profile_name: Option<String>,
    pub uuid: String,
    pub xuid: String,
    pub token: String,
    pub ely: bool,
    pub betafix: bool,
    pub versions_path: String,
    pub assets_path: String,
    pub libs_path: String,
    pub native_path: String,
    pub game_path: String,
    // None runs the game from game_path
    pub spawn_path: Option<String>,
    // None or an empty string: the Java installed in runtime_path, else `java` from PATH
    pub java_path: Option<String>,
    // None does not look for installed Java
    pub runtime_path: Option<String>,
    pub custom_jvm_args: Vec<String>,
    pub custom_game_args: Vec<String>,
    /// Used instead of `versions/<id>/<id>.json`. A JAR of the same name beside it
    /// is used if `client_jar` is not given.
    pub version_json: Option<String>,
    /// Used instead of the installed client JAR. Not with NeoForge, nor with Forge for
    /// 1.13 and newer.
    pub client_jar: Option<String>,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            version_id: String::new(),
            fabric_version: None,
            quilt_version: None,
            neoforge_version: None,
            forge_version: None,
            ram_count: "2G".to_string(),
            username: String::new(),
            profile_name: None,
            uuid: String::new(),
            xuid: String::new(),
            token: String::new(),
            ely: false,
            betafix: false,
            versions_path: String::new(),
            assets_path: String::new(),
            libs_path: String::new(),
            native_path: String::new(),
            game_path: String::new(),
            spawn_path: None,
            java_path: None,
            runtime_path: None,
            custom_jvm_args: Vec::new(),
            custom_game_args: Vec::new(),
            version_json: None,
            client_jar: None,
        }
    }
}

impl LaunchOptions {
    pub fn spawn_dir(&self) -> &str {
        self.spawn_path.as_deref().unwrap_or(&self.game_path)
    }
}
impl std::fmt::Debug for LaunchOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaunchOptions")
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}
