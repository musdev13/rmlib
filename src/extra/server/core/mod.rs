//! What runs a server: `server.jar` of Mojang as it is, or a core that loads mods or
//! plugins, or a jar of the user's own. The choice is stored as `core`, `core_version`
//! and `jar` in `rml-server.json`; without them the server is vanilla and gets the
//! newest build.

mod bukkit;
mod forge;
mod loader;
mod neoforge;
pub(super) mod net;

use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::custom::is_jar_name;
use super::error::ServerError;
use super::store::{CONFIG_FILE, Servers, read_object};
use net::Sources;

pub(super) use bukkit::has_fixed_log4j;
pub(super) use neoforge::arguments_file;

const KEY: &str = "core";
const BUILD_KEY: &str = "core_version";
const JAR_KEY: &str = "jar";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ServerCore {
    /// The server of Mojang.
    #[default]
    Vanilla,
    Fabric,
    Quilt,
    NeoForge,
    Forge,
    Paper,
    Folia,
    Purpur,
    /// A server jar of the user's own, see [`Servers::adopt`].
    Custom,
}

impl ServerCore {
    pub const ALL: [ServerCore; 9] = [
        ServerCore::Vanilla,
        ServerCore::Fabric,
        ServerCore::Quilt,
        ServerCore::NeoForge,
        ServerCore::Forge,
        ServerCore::Paper,
        ServerCore::Folia,
        ServerCore::Purpur,
        ServerCore::Custom,
    ];

    /// As it is stored, and as [`ServerCore::parse`] reads it.
    pub fn as_str(&self) -> &'static str {
        match self {
            ServerCore::Vanilla => "vanilla",
            ServerCore::Fabric => "fabric",
            ServerCore::Quilt => "quilt",
            ServerCore::NeoForge => "neoforge",
            ServerCore::Forge => "forge",
            ServerCore::Paper => "paper",
            ServerCore::Folia => "folia",
            ServerCore::Purpur => "purpur",
            ServerCore::Custom => "custom",
        }
    }

    /// Upper and lower case count as the same.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|core| core.as_str().eq_ignore_ascii_case(text))
    }

    /// The name to show.
    pub fn title(&self) -> &'static str {
        match self {
            ServerCore::Vanilla => "Vanilla",
            ServerCore::Fabric => "Fabric",
            ServerCore::Quilt => "Quilt",
            ServerCore::NeoForge => "NeoForge",
            ServerCore::Forge => "Forge",
            ServerCore::Paper => "Paper",
            ServerCore::Folia => "Folia",
            ServerCore::Purpur => "Purpur",
            ServerCore::Custom => "Custom",
        }
    }

    /// The directory in that of the server from which it loads mods or plugins.
    pub fn content_dir(&self) -> Option<&'static str> {
        match self {
            ServerCore::Vanilla | ServerCore::Custom => None,
            ServerCore::Fabric | ServerCore::Quilt | ServerCore::NeoForge | ServerCore::Forge => {
                Some("mods")
            }
            ServerCore::Paper | ServerCore::Folia | ServerCore::Purpur => Some("plugins"),
        }
    }

    /// The loaders, as Modrinth names them, whose files it takes; its own is first.
    pub fn loaders(&self) -> &'static [&'static str] {
        match self {
            ServerCore::Vanilla | ServerCore::Custom => &[],
            ServerCore::Fabric => &["fabric"],
            ServerCore::Quilt => &["quilt", "fabric"],
            ServerCore::NeoForge => &["neoforge"],
            ServerCore::Forge => &["forge"],
            ServerCore::Paper => &["paper", "spigot", "bukkit"],
            // Plugins have to be made for its threads
            ServerCore::Folia => &["folia"],
            ServerCore::Purpur => &["purpur", "paper", "spigot", "bukkit"],
        }
    }

    /// Whether it is made from Bukkit, which had a folder of its own for each dimension.
    pub(super) fn is_bukkit(&self) -> bool {
        self.content_dir() == Some("plugins")
    }
}

impl fmt::Display for ServerCore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A build of a core for one Minecraft version.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CoreBuild {
    /// The version of the loader, or the number of the build.
    pub id: String,
    pub stable: bool,
}

/// The builds of `core` for a Minecraft version, newest first. None for a version that
/// it does not support, and none for vanilla and custom, which have no builds.
pub async fn core_builds(core: ServerCore, version: &str) -> Result<Vec<CoreBuild>, ServerError> {
    builds(&Sources::default(), core, version).await
}

/// What is installed if no build is chosen: the newest stable one, or the newest of
/// all if none is stable.
pub fn default_build(builds: &[CoreBuild]) -> Option<&CoreBuild> {
    builds.iter().find(|b| b.stable).or(builds.first())
}

async fn builds(
    sources: &Sources,
    core: ServerCore,
    version: &str,
) -> Result<Vec<CoreBuild>, ServerError> {
    let listed = match core {
        ServerCore::Vanilla | ServerCore::Custom => Ok(Vec::new()),
        ServerCore::Paper | ServerCore::Folia => bukkit::paper_builds(sources, core, version)
            .await
            .map(|list| list.into_iter().map(|(build, _)| build).collect()),
        ServerCore::Purpur => bukkit::purpur_builds(sources, version).await,
        ServerCore::Fabric | ServerCore::Quilt => loader::builds(sources, core, version).await,
        ServerCore::NeoForge => neoforge::builds(sources, version).await,
        ServerCore::Forge => forge::builds(sources, version).await,
    };
    let mut list = listed.map_err(ServerError::core(core))?;
    // They become parts of paths and addresses
    list.retain(|build| is_build(&build.id));
    Ok(list)
}

/// A name that is safe in a path, an address and an argument.
pub(super) fn is_build(id: &str) -> bool {
    id.len() <= 100
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !id.contains("..")
        && !id.ends_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_+".contains(c))
}

/// How Java starts the core.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Launch {
    /// `-jar server.jar`
    #[default]
    Jar,
    /// `-jar` with the user's own jar, which is none of the files of rmlib.
    Own(String),
    /// A loader, which finds the `server.jar` of Mojang by itself.
    Classpath {
        main: String,
        libraries: Vec<String>,
        args: Vec<String>,
    },
    /// Files with the arguments, which the installer of NeoForge or Forge writes to this
    /// directory.
    ArgumentsIn(String),
    /// `-jar` with the JAR of Forge up to 1.16.5, which names the others.
    File(String),
}

/// One build and what is known of it before it is downloaded.
pub(super) struct Resolved {
    pub build: CoreBuild,
    /// When it was made, if that is known; the text begins with the date.
    pub built: String,
    file: Option<net::RemoteFile>,
}

/// The wanted build, or that of [`default_build`].
pub(super) async fn resolve(
    sources: &Sources,
    core: ServerCore,
    version: &str,
    wanted: Option<&str>,
) -> Result<Resolved, ServerError> {
    let pick = |list: &[CoreBuild]| {
        let found = match wanted {
            Some(id) => list.iter().find(|build| build.id == id),
            None => default_build(list),
        };
        let found = found.filter(|build| is_build(&build.id)).cloned();
        found.ok_or_else(|| ServerError::NoCoreBuild {
            core,
            version: version.to_string(),
            build: wanted.map(str::to_string),
        })
    };
    let failed = ServerError::core(core);
    match core {
        ServerCore::Paper | ServerCore::Folia => {
            let list = bukkit::paper_builds(sources, core, version).await;
            let list = list.map_err(failed)?;
            let (builds, files): (Vec<_>, Vec<_>) = list.into_iter().unzip();
            let build = pick(&builds)?;
            let mut found = builds.iter().zip(files).filter(|(b, _)| **b == build);
            let (built, file) = found.next().map(|(_, file)| file).unwrap_or_default();
            Ok(Resolved { build, built, file })
        }
        ServerCore::Purpur => {
            let build = pick(&builds(sources, core, version).await?)?;
            let file = bukkit::purpur_file(sources, version, &build.id).await;
            let (built, file) = file.map_err(failed)?;
            let file = Some(file);
            Ok(Resolved { build, built, file })
        }
        _ => Ok(Resolved {
            build: pick(&builds(sources, core, version).await?)?,
            built: String::new(),
            file: None,
        }),
    }
}

/// What a core needs to be put into a [`net::Stage`].
pub(super) struct Order<'a> {
    pub sources: &'a Sources,
    pub core: ServerCore,
    pub version: &'a str,
    pub resolved: &'a Resolved,
    /// `server.jar` of Mojang.
    pub game: net::RemoteFile,
    pub java: &'a Path,
}

/// Downloads and checks all files of a core, and tells how to start it.
pub(super) async fn stage(
    order: &Order<'_>,
    stage: &mut net::Stage,
    events: super::install::Events<'_>,
) -> Result<Launch, ServerError> {
    let done = match order.core {
        ServerCore::Fabric | ServerCore::Quilt => loader::stage(order, stage, events).await,
        ServerCore::NeoForge => neoforge::stage(order, stage, events).await,
        ServerCore::Forge => forge::stage(order, stage, events).await,
        _ => bukkit::stage(order, stage, events).await,
    };
    done.map_err(ServerError::core(order.core))
}

/// The chosen core of a server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct CoreChoice {
    pub core: ServerCore,
    /// `None` for the newest one at the time it is installed.
    pub build: Option<String>,
    /// The file name of the jar in the directory of the server; only for
    /// [`ServerCore::Custom`], which needs it.
    pub jar: Option<String>,
}

impl CoreChoice {
    pub fn new(core: ServerCore, build: Option<&str>) -> Self {
        Self {
            core,
            build: build.map(str::to_string),
            jar: None,
        }
    }

    /// [`ServerCore::Custom`] with the jar of this name.
    pub fn custom(jar: impl Into<String>) -> Self {
        Self {
            core: ServerCore::Custom,
            build: None,
            jar: Some(jar.into()),
        }
    }

    pub(super) fn check(&self) -> Result<(), ServerError> {
        let invalid = |text| Err(ServerError::InvalidSettings(text));
        let core = self.core;
        match &self.build {
            Some(build) if matches!(core, ServerCore::Vanilla | ServerCore::Custom) => {
                return invalid(format!(
                    "{core} has no builds to choose from, but {build:?} was asked for"
                ));
            }
            Some(build) if !is_build(build) => {
                return invalid(format!("invalid build of {}: {build:?}", core.title()));
            }
            _ => {}
        }
        match &self.jar {
            None if core == ServerCore::Custom => {
                invalid("a custom server needs the name of its jar".into())
            }
            Some(jar) if core != ServerCore::Custom => invalid(format!(
                "only a custom server has a jar of its own, but {jar:?} was given for {core}"
            )),
            Some(jar) if !is_jar_name(jar) => invalid(format!(
                "invalid server jar {jar:?}: expected the name of a .jar file in the server \
                 directory that does not start with '.', '-' or '@'"
            )),
            _ => Ok(()),
        }
    }

    /// Of the content of `rml-server.json`.
    pub(super) fn of(object: &Map<String, Value>) -> Result<Self, ServerError> {
        let text = |key: &str| match object.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.as_str())),
            Some(_) => Err(ServerError::InvalidSettings(format!(
                "{key} in {CONFIG_FILE} must be text"
            ))),
        };
        let core = match text(KEY)? {
            None => ServerCore::Vanilla,
            Some(name) => ServerCore::parse(name).ok_or_else(|| {
                ServerError::InvalidSettings(format!("unknown core {name:?} in {CONFIG_FILE}"))
            })?,
        };
        let mut choice = Self::new(core, text(BUILD_KEY)?);
        choice.jar = text(JAR_KEY)?.map(str::to_string);
        choice.check()?;
        Ok(choice)
    }

    pub(super) fn store(&self, object: &mut Map<String, Value>) {
        object.remove(KEY);
        object.remove(BUILD_KEY);
        object.remove(JAR_KEY);
        if self.core != ServerCore::Vanilla {
            object.insert(KEY.into(), self.core.as_str().into());
        }
        if let Some(build) = &self.build {
            object.insert(BUILD_KEY.into(), build.as_str().into());
        }
        if let Some(jar) = &self.jar {
            object.insert(JAR_KEY.into(), jar.as_str().into());
        }
    }
}

impl Servers {
    /// The chosen core. See [`Servers::installed_core`] for what is there.
    pub fn core(&self, name: &str) -> Result<CoreChoice, ServerError> {
        self.get(name)?.core()
    }
}

impl super::Server {
    /// The chosen core.
    pub fn core(&self) -> Result<CoreChoice, ServerError> {
        CoreChoice::of(&read_object(&self.dir)?)
    }
}

#[cfg(test)]
mod tests;
