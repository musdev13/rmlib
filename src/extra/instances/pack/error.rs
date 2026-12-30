use std::fmt;
use std::path::{Path, PathBuf};

#[cfg(feature = "curseforge")]
use crate::extra::curseforge::CurseForgeError;
use crate::extra::instances::{InstanceError, SnapshotError};
use crate::extra::modrinth::{ModrinthError, Version};
#[cfg(feature = "resman-worlds")]
use crate::extra::resman::worlds::WorldError;

#[derive(Debug)]
#[non_exhaustive]
pub enum PackError {
    Instance(InstanceError),
    Snapshot(SnapshotError),
    Modrinth(ModrinthError),
    #[cfg(feature = "curseforge")]
    CurseForge(CurseForgeError),
    #[cfg(feature = "resman-worlds")]
    World(WorldError),
    /// This build has no feature `resman-worlds`.
    NoWorldBackup,
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    NoRecord(String),
    Record {
        path: PathBuf,
        reason: String,
    },
    WrongArchive(PathBuf),
    NoSuchFile(String),
    NeedsArchive(String),
    /// The game holds its files open and writes its settings when it closes.
    Running(String),
    Linked(PathBuf),
    Changed(String),
    /// A resource pack or shader got a new name that the settings of the game cannot follow.
    Settings(String),
    NoSuchPack(String),
    NotAModpack {
        title: String,
        kind: String,
    },
    /// `None` if all versions are less stable than asked for.
    NoSuchVersion {
        title: String,
        wanted: Option<String>,
    },
    /// They have the wanted number, but are for different loaders or Minecraft versions.
    SeveralVersions {
        title: String,
        versions: Vec<Version>,
    },
    NoPackFile(String),
    NotOnModrinth(String),
    NotOnCurseForge(String),
    NeedsKey,
    RolledBack(Box<PackError>),
}

impl PackError {
    pub(in crate::extra::instances) fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.to_path_buf();
        move |source| PackError::Io { path, source }
    }
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PackError::Instance(e) => write!(f, "{e}"),
            PackError::Snapshot(e) => write!(f, "{e}"),
            PackError::Modrinth(e) => write!(f, "{e}"),
            #[cfg(feature = "curseforge")]
            PackError::CurseForge(e) => write!(f, "{e}"),
            #[cfg(feature = "resman-worlds")]
            PackError::World(e) => {
                write!(f, "cannot back up the worlds, nothing was changed: {e}")
            }
            PackError::NoWorldBackup => {
                f.write_str("this build cannot back up worlds (feature resman-worlds)")
            }
            PackError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            PackError::NoRecord(name) => write!(
                f,
                "instance '{name}' has no list of the files of a modpack: it was not made from one, or by an older version; create it from the file of the modpack again"
            ),
            PackError::Record { path, reason } => write!(f, "{}: {reason}", path.display()),
            PackError::WrongArchive(path) => write!(
                f,
                "{} is not the modpack that the instance is made of",
                path.display()
            ),
            PackError::NoSuchFile(path) => write!(f, "no such file in the modpack: {path}"),
            PackError::NeedsArchive(path) => {
                write!(f, "{path} can only be taken from the .mrpack or .zip file")
            }
            PackError::Running(name) => {
                write!(f, "instance '{name}' is running; close the game first")
            }
            PackError::Linked(path) => write!(
                f,
                "{} is behind a symbolic link; refusing to change files outside the instance",
                path.display()
            ),
            PackError::Changed(file) => write!(
                f,
                "{file} changed since the plan was made; nothing was changed"
            ),
            PackError::Settings(reason) => f.write_str(reason),
            PackError::NoSuchPack(name) => write!(f, "no modpack '{name}' on Modrinth"),
            PackError::NotAModpack { title, kind } => {
                write!(f, "{title} is a {kind}, not a modpack")
            }
            PackError::NoSuchVersion { title, wanted } => match wanted {
                Some(wanted) => write!(f, "{title} has no version {wanted}"),
                None => write!(f, "{title} has no version that is stable enough"),
            },
            PackError::SeveralVersions { title, versions } => {
                write!(
                    f,
                    "{title} has several versions with this number; take one by its id:"
                )?;
                versions.iter().try_for_each(|version| {
                    let (loaders, games) = (&version.loaders, &version.game_versions);
                    write!(
                        f,
                        "\n  {} for {} {}",
                        version.id,
                        loaders.join(", "),
                        games.join(", ")
                    )
                })
            }
            PackError::NoPackFile(version) => {
                write!(
                    f,
                    "version {version} has no .mrpack file with a hash to check"
                )
            }
            PackError::NotOnModrinth(name) => write!(
                f,
                "Modrinth does not know the .mrpack that instance '{name}' was made from; pass the file of another version"
            ),
            PackError::NotOnCurseForge(name) => write!(
                f,
                "CurseForge does not know the .zip that instance '{name}' was made from; pass the file of another version"
            ),
            PackError::NeedsKey => {
                f.write_str("a modpack of CurseForge needs an API key to ask for its files")
            }
            PackError::RolledBack(cause) => {
                write!(f, "failed, the previous state was restored: {cause}")
            }
        }
    }
}

impl std::error::Error for PackError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            PackError::Instance(e) => Some(e),
            PackError::Snapshot(e) => Some(e),
            PackError::Modrinth(e) => Some(e),
            #[cfg(feature = "curseforge")]
            PackError::CurseForge(e) => Some(e),
            #[cfg(feature = "resman-worlds")]
            PackError::World(e) => Some(e),
            PackError::Io { source, .. } => Some(source),
            PackError::RolledBack(e) => Some(e.as_ref()),
            _ => None,
        }
    }
}

impl From<InstanceError> for PackError {
    fn from(e: InstanceError) -> Self {
        PackError::Instance(e)
    }
}

impl From<SnapshotError> for PackError {
    fn from(e: SnapshotError) -> Self {
        PackError::Snapshot(e)
    }
}

impl From<ModrinthError> for PackError {
    fn from(e: ModrinthError) -> Self {
        PackError::Modrinth(e)
    }
}

#[cfg(feature = "curseforge")]
impl From<CurseForgeError> for PackError {
    fn from(e: CurseForgeError) -> Self {
        PackError::CurseForge(e)
    }
}
