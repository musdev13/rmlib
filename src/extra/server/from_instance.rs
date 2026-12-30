//! Making a server to play a world of an instance on with others.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::core::CoreChoice;
use super::error::ServerError;
use super::install::ServerEvent;
use super::properties::Properties;
use super::store::{PROPERTIES_FILE, Server, ServerConfig, Servers, write_new};
use super::{ServerCore, custom};
use crate::core::rename::rename_dir;
use crate::extra::instances::{Instance, Loader, running};
use crate::extra::resman::worlds::{WorldError, Worlds};

/// Of the metadata of a mod.
const TEXT_LIMIT: u64 = 1 << 20;

/// What [`Servers::create_from_instance`] made.
#[derive(Debug)]
#[non_exhaustive]
pub struct FromInstance {
    pub server: Server,
    /// Files of mods that were left out as they are for clients only.
    pub client_only: Vec<String>,
    /// Files of mods that were copied without Modrinth having been asked whether
    /// they run on a server.
    pub unchecked: Vec<String>,
}

fn invalid(text: impl Into<String>) -> ServerError {
    ServerError::InvalidSettings(text.into())
}

/// The Minecraft version and core of the instance.
fn core_of(instance: &Instance) -> Result<(String, CoreChoice), ServerError> {
    let version = instance.config.version_id.clone();
    let version = version.ok_or_else(|| invalid("the instance names no Minecraft version"))?;
    let versions = match &instance.config.versions {
        Some(dir) => Some(musutils::fs::expand(dir)),
        None => crate::core::config::Paths::load()
            .ok()
            .map(|paths| paths.versions_pathbuf()),
    };
    let custom = versions
        .filter(|_| crate::core::safe_name(&version) && version != "..")
        .map(|dir| dir.join(&version).join(format!("{version}.json")))
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|json| !json["inheritsFrom"].is_null());
    if custom {
        return Err(invalid(format!(
            "{version} is a custom version: there is no server core for what it adds"
        )));
    }
    let Some((loader, build)) = instance.loader() else {
        return Ok((version, CoreChoice::default()));
    };
    if build == "latest" {
        return Err(invalid(format!(
            "no {loader} release is chosen yet: launch the instance once or set an exact version"
        )));
    }
    let mut build = build.to_string();
    let core = match loader {
        Loader::Fabric => ServerCore::Fabric,
        Loader::Quilt => ServerCore::Quilt,
        Loader::Forge => ServerCore::Forge,
        Loader::NeoForge => {
            // As the core names it, see `instances::name_neoforge`
            if version == "1.20.1" && build.starts_with("47.") {
                build = format!("1.20.1-{build}");
            }
            ServerCore::NeoForge
        }
    };
    Ok((version, CoreChoice::new(core, Some(&build))))
}

/// Whether the mod says in its own metadata that it is for clients.
fn says_client(jar: &Path, core: ServerCore) -> bool {
    let Ok(mut zip) = custom::open_zip(jar) else {
        return false;
    };
    let mut json = |name: &str| {
        let mut bytes = Vec::new();
        let entry = zip.by_name(name).ok()?;
        entry.take(TEXT_LIMIT).read_to_end(&mut bytes).ok()?;
        serde_json::from_slice::<Value>(&bytes).ok()
    };
    let quilt = (core == ServerCore::Quilt)
        .then(|| json("quilt.mod.json"))
        .flatten();
    if let Some(quilt) = quilt {
        return quilt["minecraft"]["environment"] == "client";
    }
    matches!(core, ServerCore::Fabric | ServerCore::Quilt)
        && json("fabric.mod.json").is_some_and(|json| json["environment"] == "client")
}

/// The enabled mods, sorted.
fn mods_of(instance: &Instance) -> Result<Vec<(String, PathBuf)>, ServerError> {
    let dir = instance.dir.join("mods");
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(ServerError::io(&dir)(e)),
    };
    let mut mods = Vec::new();
    for entry in entries {
        let entry = entry.map_err(ServerError::io(&dir))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if name.to_ascii_lowercase().ends_with(".jar") && !name.starts_with('.') && path.is_file() {
            mods.push((name, path));
        }
    }
    mods.sort();
    Ok(mods)
}

/// Follows links: the copy is to be whole on its own.
fn copy_files(from: &Path, to: &Path, depth: usize) -> Result<(), ServerError> {
    if depth > 32 {
        return Err(invalid(format!("{} is nested too deeply", from.display())));
    }
    std::fs::create_dir_all(to).map_err(ServerError::io(to))?;
    for entry in std::fs::read_dir(from).map_err(ServerError::io(from))? {
        let entry = entry.map_err(ServerError::io(from))?;
        let (path, target) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            copy_files(&path, &target, depth + 1)?;
        } else if path.is_file() {
            std::fs::copy(&path, &target).map_err(ServerError::io(&path))?;
        }
    }
    Ok(())
}

/// Which of the files, by their SHA-1, Modrinth marks as not for servers; `None` if
/// it cannot be asked.
#[cfg(feature = "modrinth")]
async fn ask_modrinth(hashes: Vec<String>) -> Option<HashSet<String>> {
    use crate::extra::modrinth::project::get_projects;
    use crate::extra::modrinth::version::versions_from_hashes;

    let asked: Vec<&str> = hashes.iter().map(String::as_str).collect();
    let mut versions = Vec::new();
    for part in asked.chunks(500) {
        versions.extend(versions_from_hashes(part).await.ok()?);
    }
    let ids: Vec<String> = versions.iter().map(|(_, v)| v.project_id.clone()).collect();
    let mut client = HashSet::new();
    for part in ids.chunks(100) {
        for project in get_projects(part).await.ok()? {
            if project.server_side == "unsupported" {
                client.insert(project.id);
            }
        }
    }
    let of_client = versions.into_iter();
    let of_client = of_client.filter(|(_, v)| client.contains(&v.project_id));
    Some(of_client.map(|(hash, _)| hash).collect())
}

#[cfg(not(feature = "modrinth"))]
async fn ask_modrinth(_: Vec<String>) -> Option<HashSet<String>> {
    None
}

fn sha1_of(path: &Path) -> Result<String, ServerError> {
    use sha1::{Digest, Sha1};
    let bytes = std::fs::read(path).map_err(ServerError::io(path))?;
    Ok(Sha1::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

impl Servers {
    /// Creates the server `name` with the Minecraft version and loader of the
    /// instance, a copy of its world, its enabled mods except those for clients, its
    /// `config` and a free port. The EULA is not accepted and nothing is installed:
    /// see [`Servers::install`]. A failure leaves no server.
    pub async fn create_from_instance(
        &self,
        instance: &Instance,
        world: &str,
        name: &str,
        on_event: impl Fn(ServerEvent) + Send + Sync,
    ) -> Result<FromInstance, ServerError> {
        self.make_from_instance(instance, world, name, &on_event, ask_modrinth)
            .await
    }

    async fn make_from_instance<A: Future<Output = Option<HashSet<String>>>>(
        &self,
        instance: &Instance,
        world: &str,
        name: &str,
        on_event: &(dyn Fn(ServerEvent) + Send + Sync),
        ask: impl FnOnce(Vec<String>) -> A,
    ) -> Result<FromInstance, ServerError> {
        let (version, core) = core_of(instance)?;
        let config = ServerConfig::new(version);
        config.check()?;
        core.check()?;
        self.check_free(name)?;
        let worlds = Worlds::of(instance);
        // Refuses what is not a folder name
        worlds.backup_dir(world)?;
        let source = instance.dir.join("saves").join(world);
        if !source.is_dir() {
            return Err(WorldError::NotFound(world.to_string()).into());
        }
        // Old versions do not lock their world
        if running(&instance.dir) {
            return Err(WorldError::InUse(world.to_string()).into());
        }

        // Asked first, so that nothing is left if it takes long and is given up
        let (mut mods, mut client_only) = (Vec::new(), Vec::new());
        if core.core != ServerCore::Vanilla {
            for (file, path) in mods_of(instance)? {
                match says_client(&path, core.core) {
                    true => client_only.push(file),
                    false => mods.push((file, sha1_of(&path)?, path)),
                }
            }
        }
        let mut unchecked = Vec::new();
        if !mods.is_empty() {
            on_event(ServerEvent::CheckingMods { count: mods.len() });
            let hashes = mods.iter().map(|(_, sha1, _)| sha1.clone()).collect();
            match ask(hashes).await {
                Some(client) => mods.retain(|(file, sha1, _)| {
                    let left = client.contains(sha1);
                    if left {
                        client_only.push(file.clone());
                    }
                    !left
                }),
                None => unchecked = mods.iter().map(|(file, ..)| file.clone()).collect(),
            }
        }
        client_only.sort();

        on_event(ServerEvent::CopyingWorld);
        let staging = self.staging()?;
        let dir = staging.path();
        let server_worlds = Worlds::server(dir);
        let staged = server_worlds.stage_import(&source)?;
        staged.merge_dimensions()?;
        let target = dir.join("world");
        rename_dir(&staged.world(), &target).map_err(ServerError::io(&target))?;
        drop(staged);
        // What the staging left is not for the server
        let _ = std::fs::remove_file(dir.join(".rml-lock"));
        if !mods.is_empty() {
            let into = dir.join("mods");
            std::fs::create_dir(&into).map_err(ServerError::io(&into))?;
            for (file, _, path) in &mods {
                std::fs::copy(path, into.join(file)).map_err(ServerError::io(path))?;
            }
        }
        let settings = instance.dir.join("config");
        if core.core != ServerCore::Vanilla && settings.is_dir() {
            copy_files(&settings, &dir.join("config"), 0)?;
        }
        let mut properties = Properties::new_server();
        properties.set("server-port", &self.free_port()?.to_string());
        properties.write(&dir.join(PROPERTIES_FILE))?;
        write_new(dir, &config, &core)?;
        Ok(FromInstance {
            server: self.commit(staging, name)?,
            client_only,
            unchecked,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::extra::instances::Instances;
    use crate::extra::profiles::InstanceConfig;

    fn jar(path: &Path, metadata: &str) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        zip.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(metadata.as_bytes()).unwrap();
        zip.finish().unwrap();
    }

    #[tokio::test]
    async fn an_instance_becomes_a_server_without_client_mods() {
        let temp = tempfile::tempdir().unwrap();
        let instances = Instances::at(temp.path().join("instances"));
        let config = InstanceConfig {
            version_id: Some("1.21.1".into()),
            fabric: Some("0.16.0".into()),
            versions: Some(temp.path().join("versions")),
            ..Default::default()
        };
        let instance = instances.create("game", &config).unwrap();
        for file in ["saves/w/level.dat", "saves/w/DIM-1/x", "config/a/b.toml"] {
            let path = instance.dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        let mods = instance.dir.join("mods");
        std::fs::create_dir(&mods).unwrap();
        jar(&mods.join("both.jar"), r#"{"id":"a"}"#);
        jar(&mods.join("shiny.jar"), r#"{"environment":"client"}"#);
        jar(&mods.join("marked.jar"), r#"{"id":"b"}"#);
        jar(&mods.join("off.jar.disabled"), "{}");

        let servers = Servers::at(temp.path().join("servers"));
        let marked = sha1_of(&mods.join("marked.jar")).unwrap();
        let made = servers
            .make_from_instance(&instance, "w", "s", &|_| {}, async |_| {
                Some(HashSet::from([marked]))
            })
            .await
            .unwrap();
        assert_eq!(made.client_only, ["marked.jar", "shiny.jar"]);
        assert!(made.unchecked.is_empty());
        let dir = &made.server.dir;
        for file in ["world/level.dat", "world/DIM-1/x", "config/a/b.toml"] {
            assert!(dir.join(file).is_file(), "{file}");
        }
        assert_eq!(std::fs::read_dir(dir.join("mods")).unwrap().count(), 1);
        let choice = made.server.core().unwrap();
        assert_eq!(choice, CoreChoice::new(ServerCore::Fabric, Some("0.16.0")));
        assert!(!made.server.eula_accepted().unwrap());

        let offline = servers
            .make_from_instance(&instance, "w", "t", &|_| {}, async |_| None)
            .await
            .unwrap();
        assert_eq!(offline.unchecked, ["both.jar", "marked.jar"]);
        assert_ne!(
            offline.server.properties().unwrap().port().unwrap(),
            made.server.properties().unwrap().port().unwrap()
        );
        let absent = servers.make_from_instance(&instance, "no", "u", &|_| {}, async |_| None);
        assert!(absent.await.is_err());
        assert_eq!(servers.names().unwrap(), ["s", "t"]);
    }

    #[tokio::test]
    async fn a_forge_instance_becomes_a_forge_server() {
        let temp = tempfile::tempdir().unwrap();
        let instances = Instances::at(temp.path().join("instances"));
        let mut config = InstanceConfig {
            version_id: Some("1.20.1".into()),
            forge: Some("47.3.0".into()),
            versions: Some(temp.path().join("versions")),
            ..Default::default()
        };
        let instance = instances.create("game", &config).unwrap();
        for file in ["saves/w/level.dat", "mods/a.jar"] {
            let path = instance.dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        let servers = Servers::at(temp.path().join("servers"));
        let made = servers
            .make_from_instance(&instance, "w", "s", &|_| {}, async |_| None)
            .await
            .unwrap();
        let choice = made.server.core().unwrap();
        assert_eq!(choice, CoreChoice::new(ServerCore::Forge, Some("47.3.0")));
        assert!(made.server.dir.join("mods/a.jar").is_file());

        config.forge = Some("latest".into());
        let instance = instances.create("newest", &config).unwrap();
        assert!(core_of(&instance).is_err());
    }
}
