use std::fmt;
use std::path::{Path, PathBuf};

use super::{EULA_URL, ServerCore};
use crate::core::version::ErrorType;
use crate::extra::instances::InstanceError;
#[cfg(feature = "modrinth")]
use crate::extra::instances::UpgradeError;
#[cfg(feature = "modrinth")]
use crate::extra::modrinth::ModrinthError;
use crate::extra::resman::worlds::WorldError;

#[derive(Debug)]
#[non_exhaustive]
pub enum ServerError {
    InvalidName {
        name: String,
        reason: &'static str,
    },
    /// Names that differ only in case count as the same.
    AlreadyExists(String),
    NotFound(String),
    /// The directory has no `rml-server.json`.
    NotAServer(PathBuf),
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    Config(musutils::fs::config::ConfigError),
    Version(ErrorType),
    /// Settings that cannot be stored or started with.
    InvalidSettings(String),
    /// Mojang has no server file for this version; [`super::ServerCore::Custom`] can
    /// run one of the user's own.
    NoServerFile(String),
    Download(String),
    Java(String),
    /// `server.jar` of the chosen version is not there.
    NotInstalled(String),
    /// The EULA of Mojang was not accepted, see [`EULA_URL`].
    EulaNotAccepted(String),
    AlreadyRunning(String),
    NotRunning(String),
    /// The background process is gone, but Java still runs. `verified` is false where
    /// the system does not tell whether it is the same process or one that got its number.
    Orphaned {
        name: String,
        pid: u32,
        verified: bool,
        /// The file that names the process.
        record: PathBuf,
    },
    /// Another program has the world open.
    WorldInUse(PathBuf),
    PortInUse {
        address: String,
        port: u16,
    },
    /// The background process runs but does not answer.
    NoAnswer(String),
    /// The background process did not do what it was asked.
    Refused(String),
    /// A backup, restore or version change of it is being made.
    Busy(String),
    /// Going back to an older version may damage the world and was not allowed.
    Downgrade {
        from: String,
        to: String,
    },
    /// The server is vanilla, or custom and nothing tells what it loads, see
    /// [`super::Servers::set_content`].
    NoContent(String),
    /// A modpack that cannot become a server.
    Pack(String),
    /// Planning or applying a change of mods or plugins.
    #[cfg(feature = "modrinth")]
    Content(Box<UpgradeError>),
    #[cfg(feature = "modrinth")]
    Modrinth(ModrinthError),
    World(WorldError),
    /// The world was last played in a newer Minecraft version than the server is of.
    NewerWorld {
        world: String,
        server: String,
    },
    /// The core has nothing for this Minecraft version, or not this `build`.
    NoCoreBuild {
        core: ServerCore,
        version: String,
        build: Option<String>,
    },
    /// The files of a core could not be found, downloaded or installed.
    Core {
        core: ServerCore,
        reason: String,
    },
    /// [`super::public_ip`] got no answer it could use.
    PublicIp(String),
}

impl ServerError {
    pub(super) fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.to_path_buf();
        move |source| ServerError::Io { path, source }
    }

    pub(super) fn core(core: ServerCore) -> impl FnOnce(String) -> Self {
        move |reason| ServerError::Core { core, reason }
    }
}

impl fmt::Display for ServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ServerError::InvalidName { name, reason } => {
                write!(f, "invalid server name {name:?}: {reason}")
            }
            ServerError::AlreadyExists(name) => write!(f, "server '{name}' already exists"),
            ServerError::NotFound(name) => write!(f, "server '{name}' not found"),
            ServerError::NotAServer(path) => {
                write!(f, "{} has no rml-server.json: not a server", path.display())
            }
            ServerError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            ServerError::Json { path, source } => write!(f, "{}: {source}", path.display()),
            ServerError::Config(e) => write!(f, "config error: {e}"),
            ServerError::Version(e) => write!(f, "{e}"),
            ServerError::InvalidSettings(msg) => f.write_str(msg),
            ServerError::NoServerFile(version) => write!(
                f,
                "Minecraft {version} has no server file: Mojang offers them for 1.2.5 and newer. \
                 A server jar of your own can be run with the custom core"
            ),
            ServerError::Download(msg) => write!(f, "server.jar: {msg}"),
            ServerError::Java(msg) => write!(f, "java: {msg}"),
            ServerError::NotInstalled(version) => {
                write!(f, "the server of Minecraft {version} is not installed")
            }
            ServerError::EulaNotAccepted(name) => write!(
                f,
                "server '{name}' needs the Minecraft EULA to be accepted first: {EULA_URL}"
            ),
            ServerError::AlreadyRunning(name) => write!(f, "server '{name}' is already running"),
            ServerError::NotRunning(name) => write!(f, "server '{name}' is not running"),
            ServerError::Orphaned {
                name,
                pid,
                verified: true,
                ..
            } => write!(
                f,
                "server '{name}' lost its background process, but its Java (process {pid}) still runs and has to be ended by force"
            ),
            ServerError::Orphaned {
                name,
                pid,
                verified: false,
                record,
            } => write!(
                f,
                "server '{name}' lost its background process, and process {pid} may be its Java: this system does not tell. End it yourself if it is; if it is not, remove {}",
                record.display()
            ),
            ServerError::WorldInUse(path) => write!(
                f,
                "the world {} is open in another program, maybe a server started without rml",
                path.display()
            ),
            ServerError::PortInUse { address, port } => write!(
                f,
                "port {port} of {address} is already in use: stop what uses it or choose another port"
            ),
            ServerError::NoAnswer(name) => {
                write!(
                    f,
                    "the background process of server '{name}' does not answer"
                )
            }
            ServerError::Refused(reason) => f.write_str(reason),
            ServerError::Busy(name) => write!(
                f,
                "server '{name}' is busy: its files are being backed up, restored or changed"
            ),
            ServerError::Downgrade { from, to } => write!(
                f,
                "Minecraft {to} is not newer than {from}: an older version may damage the world"
            ),
            ServerError::World(e) => write!(f, "{e}"),
            ServerError::NewerWorld { world, server } => write!(
                f,
                "the world was played in Minecraft {world}, which is newer than {server}: \
                 an older server may damage it"
            ),
            ServerError::NoContent(name) => write!(
                f,
                "server '{name}' is vanilla, or nothing tells whether its own jar loads mods or \
                 plugins: choose another core first, or what the jar loads"
            ),
            ServerError::Pack(reason) => write!(f, "modpack: {reason}"),
            #[cfg(feature = "modrinth")]
            ServerError::Content(e) => write!(f, "{e}"),
            #[cfg(feature = "modrinth")]
            ServerError::Modrinth(e) => write!(f, "{e}"),
            ServerError::NoCoreBuild {
                core,
                version,
                build: Some(build),
            } => write!(
                f,
                "{} has no build {build} for Minecraft {version}",
                core.title()
            ),
            ServerError::NoCoreBuild { core, version, .. } => {
                write!(f, "{} has no build for Minecraft {version}", core.title())
            }
            ServerError::PublicIp(reason) => write!(f, "public IP: {reason}"),
            ServerError::Core { core, reason } => write!(f, "{}: {reason}", core.title()),
        }
    }
}

impl std::error::Error for ServerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ServerError::Io { source, .. } => Some(source),
            ServerError::Json { source, .. } => Some(source),
            ServerError::Config(e) => Some(e),
            ServerError::Version(e) => Some(e),
            ServerError::World(e) => Some(e),
            #[cfg(feature = "modrinth")]
            ServerError::Content(e) => Some(e.as_ref()),
            #[cfg(feature = "modrinth")]
            ServerError::Modrinth(e) => Some(e),
            _ => None,
        }
    }
}

impl From<musutils::fs::config::ConfigError> for ServerError {
    fn from(e: musutils::fs::config::ConfigError) -> Self {
        ServerError::Config(e)
    }
}

#[cfg(feature = "modrinth")]
impl From<UpgradeError> for ServerError {
    fn from(e: UpgradeError) -> Self {
        ServerError::Content(Box::new(e))
    }
}

#[cfg(feature = "modrinth")]
impl From<ModrinthError> for ServerError {
    fn from(e: ModrinthError) -> Self {
        ServerError::Modrinth(e)
    }
}

impl From<WorldError> for ServerError {
    fn from(e: WorldError) -> Self {
        ServerError::World(e)
    }
}

/// Of finding and installing Java, which servers share with instances.
impl From<InstanceError> for ServerError {
    fn from(e: InstanceError) -> Self {
        match e {
            InstanceError::Java(msg) => ServerError::Java(msg),
            InstanceError::Version(e) => ServerError::Version(e),
            InstanceError::Config(e) => ServerError::Config(e),
            e => ServerError::Java(e.to_string()),
        }
    }
}
