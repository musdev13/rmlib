//! Making a server out of a Modrinth modpack.

use std::path::Path;

use super::ServerCore;
use super::core::CoreChoice;
use super::error::ServerError;
use super::properties::Properties;
use super::store::{PROPERTIES_FILE, Server, ServerConfig, Servers, write_choice};
use crate::extra::instances::{name_forge, name_neoforge, sanitize_name};
use crate::extra::modrinth::{MrpackInfo, PackSide, install_side, read_mrpack_info};

/// What a pack must not bring: it is for `rml` and the user to make.
const RESERVED: [&str; 4] = ["rml-server.json", "rml-host", "eula.txt", "server.jar"];

const PLAYER_LISTS: [&str; 8] = [
    "ops.json",
    "whitelist.json",
    "banned-players.json",
    "banned-ips.json",
    "ops.txt",
    "white-list.txt",
    "banned-players.txt",
    "banned-ips.txt",
];

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ServerPackImport {
    pub server: Server,
    /// Downloaded files and overrides.
    pub files: usize,
}

/// The Minecraft version and core the pack asks for.
fn pack_core(info: &MrpackInfo) -> Result<(String, CoreChoice), ServerError> {
    let mut minecraft = None;
    let mut choice = CoreChoice::default();
    for (dependency, version) in &info.dependencies {
        let core = match dependency.as_str() {
            "minecraft" => {
                minecraft = Some(version.clone());
                continue;
            }
            "fabric-loader" => ServerCore::Fabric,
            "quilt-loader" => ServerCore::Quilt,
            "neoforge" => ServerCore::NeoForge,
            "forge" => ServerCore::Forge,
            other => {
                return Err(ServerError::Pack(format!("no server core for {other}")));
            }
        };
        if choice.core != ServerCore::Vanilla {
            return Err(ServerError::Pack("more than one loader".into()));
        }
        choice = CoreChoice::new(core, Some(version));
    }
    let minecraft = minecraft
        .ok_or_else(|| ServerError::Pack("no minecraft version in dependencies".into()))?;
    if let Some(build) = &mut choice.build {
        match choice.core {
            ServerCore::NeoForge => name_neoforge(&minecraft, build),
            ServerCore::Forge => name_forge(&minecraft, build),
            _ => {}
        }
    }
    choice.check()?;
    Ok((minecraft, choice))
}

/// Those of the pack, but reached like those of a new server.
fn pack_properties(path: &Path) -> Result<Properties, ServerError> {
    let new = Properties::new_server();
    if !path.exists() {
        return Ok(new);
    }
    let mut properties = Properties::read(path)?;
    for key in ["server-ip", "server-port", "online-mode", "white-list"] {
        if key == "white-list" && properties.get(key).is_some() {
            continue;
        }
        if let Some(value) = new.get(key) {
            properties.set(key, value);
        }
    }
    // A stranger's pack must not open the console to its author
    for key in ["enable-rcon", "management-server-enabled"] {
        if properties.get(key).is_some() {
            properties.set(key, "false");
        }
    }
    for key in ["rcon.password", "management-server-secret"] {
        properties.remove(key);
    }
    // The world stays in the directory of the server
    if (properties.get("level-name")).is_some_and(|name| !crate::core::safe_name(name)) {
        properties.set("level-name", "world");
    }
    Ok(properties)
}

impl Servers {
    /// Creates a server from an `.mrpack`, named `name` or after the pack, with the
    /// files for servers. Nothing is downloaded for a pack that cannot be installed,
    /// and a failure leaves no server behind. The EULA is not accepted and nothing
    /// is installed: see [`Servers::install`].
    pub async fn import_mrpack(
        &self,
        archive: &Path,
        name: Option<&str>,
        on_progress: impl Fn(usize, usize) + Send + Sync,
    ) -> Result<ServerPackImport, ServerError> {
        let info = read_mrpack_info(archive)?;
        let (version, core) = pack_core(&info)?;
        let config = ServerConfig::new(version);
        config.check()?;
        let name = match name {
            Some(name) => name.to_string(),
            None if !info.name.trim().is_empty() => sanitize_name(&info.name),
            None => sanitize_name(&archive.file_stem().unwrap_or_default().to_string_lossy()),
        };
        // Checked first: a taken name must not cost a download
        self.check_free(&name)?;
        let staging = self.staging()?;
        let dir = staging.path();
        let files = install_side(archive, dir, PackSide::Server, &RESERVED, &on_progress).await?;
        let properties = dir.join(PROPERTIES_FILE);
        pack_properties(&properties)?.write(&properties)?;
        // Who may do what is not for a stranger's pack to say
        for list in PLAYER_LISTS {
            match std::fs::remove_file(dir.join(list)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(ServerError::io(&dir.join(list))(e));
                }
                _ => {}
            }
        }
        // `write_choice` reads what is there
        super::store::write_object(dir, &Default::default())?;
        write_choice(dir, &config, &core)?;
        Ok(ServerPackImport {
            server: self.commit(staging, &name)?,
            files: files.len(),
        })
    }
}
