//! What a server loads: mods or plugins, and those of which loader. The cores of rmlib
//! say it; of a jar of the user's own it is found out, or chosen.

use std::collections::HashMap;
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use serde_json::Value;

use super::core::ServerCore;
use super::custom::open_zip;
use super::error::ServerError;
use super::store::{CONFIG_FILE, Server, Servers, read_object, write_object};

const KEY: &str = "loads";
/// Of a manifest or a list in a jar, which are much smaller.
const TEXT_LIMIT: u64 = 256 * 1024;

/// What a server loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ServerContent {
    /// Mods of a loader that is not known: they are managed, but none can be looked up.
    Mods,
    /// Plugins for Bukkit and Spigot.
    Plugins,
    /// The same as this core, which is one with a [`ServerCore::content_dir`].
    Of(ServerCore),
}

impl ServerContent {
    pub const ALL: [ServerContent; 9] = [
        ServerContent::Mods,
        ServerContent::Of(ServerCore::Fabric),
        ServerContent::Of(ServerCore::Quilt),
        ServerContent::Of(ServerCore::NeoForge),
        ServerContent::Of(ServerCore::Forge),
        ServerContent::Plugins,
        ServerContent::Of(ServerCore::Paper),
        ServerContent::Of(ServerCore::Folia),
        ServerContent::Of(ServerCore::Purpur),
    ];

    fn of(core: ServerCore) -> Option<Self> {
        core.content_dir().map(|_| ServerContent::Of(core))
    }

    /// As it is stored, and as [`ServerContent::parse`] reads it.
    pub fn as_str(&self) -> &'static str {
        match self {
            ServerContent::Mods => "mods",
            ServerContent::Plugins => "plugins",
            ServerContent::Of(core) => core.as_str(),
        }
    }

    /// Upper and lower case count as the same.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|content| content.as_str().eq_ignore_ascii_case(text))
    }

    /// The directory in that of the server: `mods` or `plugins`.
    pub fn dir(&self) -> &'static str {
        match self {
            ServerContent::Mods => "mods",
            ServerContent::Plugins => "plugins",
            ServerContent::Of(core) => core.content_dir().unwrap_or("mods"),
        }
    }

    /// The loaders, as Modrinth names them, whose files it takes. None for
    /// [`ServerContent::Mods`], of which nothing can be installed from there.
    pub fn loaders(&self) -> &'static [&'static str] {
        match self {
            ServerContent::Mods => &[],
            ServerContent::Plugins => &["spigot", "bukkit"],
            ServerContent::Of(core) => core.loaders(),
        }
    }
}

impl fmt::Display for ServerContent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Of the class that a jar starts with, and the list of a Paperclip.
fn of_jar(path: &Path) -> Option<ServerContent> {
    let mut zip = open_zip(path).ok()?;
    let mut text = |name: &str| {
        let mut bytes = Vec::new();
        let entry = zip.by_name(name).ok()?;
        entry.take(TEXT_LIMIT).read_to_end(&mut bytes).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    };
    let manifest = text("META-INF/MANIFEST.MF")?;
    let main = manifest
        .lines()
        .find_map(|line| line.strip_prefix("Main-Class:"))?
        .trim();
    let starts = |package: &str| main.starts_with(package);
    if starts("net.fabricmc.") {
        Some(ServerContent::Of(ServerCore::Fabric))
    } else if starts("org.quiltmc.") {
        Some(ServerContent::Of(ServerCore::Quilt))
    } else if starts("net.minecraftforge.") || starts("cpw.mods.fml.") {
        Some(ServerContent::Of(ServerCore::Forge))
    } else if starts("io.papermc.paperclip.") || starts("com.destroystokyo.paperclip.") {
        // `<hash> 1.20.1 1.20.1/purpur-1.20.1.jar`; old ones have no list
        let list = text("META-INF/versions.list").unwrap_or_default();
        let made = |core: &str| list.contains(&format!("/{core}-"));
        Some(ServerContent::Of(if made("folia") {
            ServerCore::Folia
        } else if made("purpur") {
            ServerCore::Purpur
        } else {
            ServerCore::Paper
        }))
    } else {
        starts("org.bukkit.").then_some(ServerContent::Plugins)
    }
}

type Known = HashMap<PathBuf, (u64, Option<SystemTime>, Option<ServerContent>)>;

/// [`of_jar`], which is asked for again and again, once for each jar.
fn known_of_jar(path: &Path) -> Option<ServerContent> {
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    let metadata = path.metadata().ok()?;
    let (size, modified) = (metadata.len(), metadata.modified().ok());
    let known = KNOWN.get_or_init(Mutex::default);
    let lock = || known.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((s, m, found)) = lock().get(path)
        && (*s, *m) == (size, modified)
    {
        return *found;
    }
    let found = of_jar(path);
    lock().insert(path.to_path_buf(), (size, modified, found));
    found
}

/// Of the directories that are there, if only one of them is or has jars.
fn of_directories(server: &Path) -> Option<ServerContent> {
    let jars = |dir: &str| {
        let entries = std::fs::read_dir(server.join(dir)).ok()?;
        let mut names = entries.flatten().map(|e| e.file_name());
        Some(names.any(|n| n.to_string_lossy().to_lowercase().contains(".jar")))
    };
    match (jars("mods"), jars("plugins")) {
        (Some(_), None) | (Some(true), Some(false)) => Some(ServerContent::Mods),
        (None, Some(_)) | (Some(false), Some(true)) => Some(ServerContent::Plugins),
        _ => None,
    }
}

impl Server {
    /// What was chosen with [`Servers::set_content`].
    pub fn chosen_content(&self) -> Result<Option<ServerContent>, ServerError> {
        let object = read_object(&self.dir)?;
        let stored = match object.get(KEY) {
            None | Some(Value::Null) => return Ok(None),
            Some(stored) => stored,
        };
        let content = stored.as_str().and_then(ServerContent::parse);
        content.map(Some).ok_or_else(|| {
            ServerError::InvalidSettings(format!("{KEY} in {CONFIG_FILE} cannot be {stored}"))
        })
    }

    /// What the server loads: that of its core. Of a custom one what was chosen, else
    /// what its jar or its directories show. `None` for vanilla, and if nothing tells.
    pub fn content(&self) -> Result<Option<ServerContent>, ServerError> {
        let choice = self.core()?;
        let Some(jar) = choice.jar.filter(|_| choice.core == ServerCore::Custom) else {
            return Ok(ServerContent::of(choice.core));
        };
        if let Some(chosen) = self.chosen_content()? {
            return Ok(Some(chosen));
        }
        Ok(known_of_jar(&self.dir.join(jar)).or_else(|| of_directories(&self.dir)))
    }
}

impl Servers {
    /// Chooses what a custom server loads; `None` to find it out. Other servers load
    /// what their core does.
    pub fn set_content(
        &self,
        name: &str,
        content: Option<ServerContent>,
    ) -> Result<(), ServerError> {
        let server = self.get(name)?;
        if server.core()?.core != ServerCore::Custom {
            return Err(ServerError::InvalidSettings(format!(
                "server '{name}' loads what its core does: only of a jar of your own it can be chosen"
            )));
        }
        let mut object = read_object(&server.dir)?;
        match content {
            Some(content) => object.insert(KEY.into(), content.as_str().into()),
            None => object.remove(KEY),
        };
        write_object(&server.dir, &object)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extra::server::{Properties, ServerConfig};
    use std::io::Write;

    fn jar(path: &Path, main: &str, list: Option<&str>) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("META-INF/MANIFEST.MF", options).unwrap();
        write!(zip, "Manifest-Version: 1.0\r\nMain-Class: {main}\r\n").unwrap();
        if let Some(list) = list {
            zip.start_file("META-INF/versions.list", options).unwrap();
            zip.write_all(list.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn jars_show_what_they_load() {
        use ServerContent::{Of, Plugins};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jar");
        let clip = "io.papermc.paperclip.Main";
        for (main, list, expected) in [
            (
                "net.fabricmc.installer.ServerLauncher",
                None,
                Some(Of(ServerCore::Fabric)),
            ),
            (
                "org.quiltmc.loader.impl.launch.server.QuiltServerLauncher",
                None,
                Some(Of(ServerCore::Quilt)),
            ),
            (
                "net.minecraftforge.fml.relauncher.ServerLaunchWrapper",
                None,
                Some(Of(ServerCore::Forge)),
            ),
            (
                "cpw.mods.fml.relauncher.ServerLaunchWrapper",
                None,
                Some(Of(ServerCore::Forge)),
            ),
            (
                clip,
                Some("0 1.20.1 1.20.1/purpur-1.20.1.jar"),
                Some(Of(ServerCore::Purpur)),
            ),
            (
                clip,
                Some("0 1.20.1 1.20.1/folia-1.20.1.jar"),
                Some(Of(ServerCore::Folia)),
            ),
            (clip, None, Some(Of(ServerCore::Paper))),
            ("org.bukkit.craftbukkit.Main", None, Some(Plugins)),
            ("net.minecraft.server.MinecraftServer", None, None),
        ] {
            jar(&path, main, list);
            assert_eq!(of_jar(&path), expected, "{main} {list:?}");
        }
        std::fs::write(&path, "no zip").unwrap();
        assert_eq!(of_jar(&path), None);
    }

    #[test]
    fn a_custom_server_loads_what_is_chosen_or_found() {
        let home = tempfile::tempdir().unwrap();
        let servers = Servers::at(home.path().join("servers"));
        let source = home.path().join("own.jar");
        jar(&source, "net.minecraft.server.MinecraftServer", None);
        let (config, properties) = (ServerConfig::new("b1.7.3"), Properties::new_server());
        let server = servers
            .create_custom("my", &config, &properties, &source)
            .unwrap();
        let content = || servers.get("my").unwrap().content().unwrap();
        assert_eq!(content(), None);

        std::fs::create_dir(server.dir.join("mods")).unwrap();
        assert_eq!(content(), Some(ServerContent::Mods));
        std::fs::create_dir(server.dir.join("plugins")).unwrap();
        assert_eq!(content(), None);
        std::fs::write(server.dir.join("plugins/a.jar.disabled"), "").unwrap();
        assert_eq!(content(), Some(ServerContent::Plugins));

        let fabric = ServerContent::Of(ServerCore::Fabric);
        servers.set_content("my", Some(fabric)).unwrap();
        assert_eq!(content(), Some(fabric));
        // Other settings keep it
        servers.save(&servers.get("my").unwrap()).unwrap();
        assert_eq!(content(), Some(fabric));
        servers.set_content("my", None).unwrap();
        // The jar says more than the directories
        jar(&server.dir.join("own.jar"), "org.quiltmc.Main", None);
        assert_eq!(content(), Some(ServerContent::Of(ServerCore::Quilt)));

        servers.create("plain", &config, &properties).unwrap();
        assert_eq!(servers.get("plain").unwrap().content().unwrap(), None);
        assert!(servers.set_content("plain", Some(fabric)).is_err());
    }

    #[test]
    fn names_are_read_as_they_are_stored() {
        for content in ServerContent::ALL {
            assert_eq!(ServerContent::parse(content.as_str()), Some(content));
            assert!(["mods", "plugins"].contains(&content.dir()));
        }
        assert_eq!(ServerContent::parse("custom"), None);
    }
}
