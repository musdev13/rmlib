//! Giving a server a world from elsewhere.

use std::io::Read;
use std::path::{Path, PathBuf};

use super::error::ServerError;
use super::install::{Context, Installed, description, release_time};
use super::loads::ServerContent;
use super::store::{Server, Servers};
use super::{ServerCore, custom};
use crate::extra::nbt::{self, Tag};
use crate::extra::resman::worlds::{BackupInfo, BackupReason};

/// A `level.dat` unpacked; that of a large modded world has a few megabytes.
const LEVEL_LIMIT: u64 = 64 << 20;
const INT: u8 = 3;
/// The release of 1.9, the first version that writes its name into `level.dat`.
const NAMED_SINCE: &str = "2016-02-29";

/// What [`Servers::import_world`] did.
#[derive(Debug)]
#[non_exhaustive]
pub struct WorldImport {
    /// The directory of the world.
    pub world: PathBuf,
    /// The world that was replaced, if there was one.
    pub backup: Option<BackupInfo>,
    /// The Minecraft version the new world was last played in, if it says.
    pub world_version: Option<String>,
    /// False if it could not be told whether the world is of a newer version than
    /// the server.
    pub version_checked: bool,
    /// Links and special files of a folder, which were not copied.
    pub skipped: Vec<PathBuf>,
}

/// The name of the version and the data version in `level.dat`.
fn level_version(world: &Path) -> (Option<String>, Option<i32>) {
    let read = || {
        let file = std::fs::File::open(world.join("level.dat")).ok()?;
        let mut bytes = Vec::new();
        let decoder = flate2::read::GzDecoder::new(file);
        decoder.take(LEVEL_LIMIT).read_to_end(&mut bytes).ok()?;
        let (_, root) = nbt::read(&bytes).ok()?;
        let data = compound(&root, "Data")?;
        let number = match get(data, "DataVersion") {
            Some(Tag::Raw(INT, bytes)) => bytes.as_slice().try_into().ok(),
            _ => None,
        };
        let name = compound(data, "Version").and_then(|version| match get(version, "Name") {
            Some(Tag::String(name)) => Some(nbt::decode(name)),
            _ => None,
        });
        Some((name, number.map(i32::from_be_bytes)))
    };
    read().unwrap_or_default()
}

fn get<'a>(entries: &'a nbt::Entries, key: &str) -> Option<&'a Tag> {
    let found = entries.iter().find(|(name, _)| name == key.as_bytes());
    found.map(|(_, tag)| tag)
}

fn compound<'a>(entries: &'a nbt::Entries, key: &str) -> Option<&'a nbt::Entries> {
    match get(entries, key)? {
        Tag::Compound(entries) => Some(entries),
        _ => None,
    }
}

/// The data version of the jar the server runs.
fn data_version(server: &Server) -> Option<i32> {
    let choice = server.core().ok()?;
    let own = choice.core == ServerCore::Custom;
    let jar = match own {
        true => choice.jar?,
        false => "server.jar".to_string(),
    };
    let mut zip = custom::open_zip(&server.dir.join(jar)).ok()?;
    let mut bytes = Vec::new();
    let entry = zip.by_name("version.json").ok()?;
    entry.take(64 * 1024).read_to_end(&mut bytes).ok()?;
    let json: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    // `server.jar` may be of the version before a change
    if !own && json["id"] != server.config.version_id.as_str() {
        return None;
    }
    json["world_version"].as_i64()?.try_into().ok()
}

/// When the version of the server came out; empty if nothing tells.
async fn server_time(context: Option<&Context>, server: &Server) -> String {
    if let Some(known) = Installed::read(server)
        && known.version == server.config.version_id
        && !known.release_time.is_empty()
    {
        return known.release_time;
    }
    let Some(context) = context else {
        return String::new();
    };
    let time = release_time(context, server, &server.config.version_id).await;
    time.unwrap_or_default()
}

/// Whether the world is of a newer version than the server; `None` if nothing tells.
async fn newer(
    context: Option<&Context>,
    server: &Server,
    time: &str,
    (name, number): (Option<&str>, Option<i32>),
) -> Option<bool> {
    if let (Some(world), Some(own)) = (number, data_version(server)) {
        return Some(world > own);
    }
    let Some(name) = name else {
        return (time >= NAMED_SINCE).then_some(false);
    };
    if name == server.config.version_id {
        return Some(false);
    }
    // A name from a file: not for a path or an address
    if !crate::core::safe_name(name) || name == ".." {
        return None;
    }
    let json = description(&context?.shared.versions, name).await.ok()?;
    let world = json["releaseTime"].as_str().unwrap_or_default();
    // Both begin with the date and have the same form
    (!world.is_empty() && !time.is_empty()).then(|| world > time)
}

impl Servers {
    /// Gives a stopped server the world at `source`, a folder or a zip file of one,
    /// a backup too, under its `level-name`. The world it has is backed up first. A
    /// world of a newer Minecraft version is refused unless `allow_newer`.
    pub async fn import_world(
        &self,
        name: &str,
        source: &Path,
        allow_newer: bool,
    ) -> Result<WorldImport, ServerError> {
        let context = Context::load().ok();
        self.import_world_from(context.as_ref(), name, source, allow_newer)
            .await
    }

    pub(super) async fn import_world_from(
        &self,
        context: Option<&Context>,
        name: &str,
        source: &Path,
        allow_newer: bool,
    ) -> Result<WorldImport, ServerError> {
        let server = self.get(name)?;
        let _stopped = self.stopped(&server)?;
        // Read again: it may have been changed before it was held
        let server = self.get(name)?;
        let worlds = server.worlds();
        worlds.recover();
        let level = server.world_name()?;
        let staged = worlds.stage_import(source)?;
        let (version, number) = level_version(&staged.world());
        let time = server_time(context, &server).await;
        let found = newer(context, &server, &time, (version.as_deref(), number)).await;
        if found == Some(true) && !allow_newer {
            return Err(ServerError::NewerWorld {
                world: version.unwrap_or_else(|| "a newer version".into()),
                server: server.config.version_id,
            });
        }
        let bukkit = server.core()?.core.is_bukkit()
            || matches!(
                server.content()?,
                Some(ServerContent::Plugins)
                    | Some(ServerContent::Of(
                        ServerCore::Paper | ServerCore::Folia | ServerCore::Purpur
                    ))
            );
        if !bukkit {
            staged.merge_dimensions()?;
        } else if time.is_empty() || time.as_str() < "2026" {
            // Newer ones move them into the world themselves
            staged.split_dimensions()?;
        }
        let backup = worlds.replace_with(&level, &staged, BackupReason::Import)?;
        Ok(WorldImport {
            world: server.dir.join(level),
            backup,
            world_version: version,
            version_checked: found.is_some(),
            skipped: staged.skipped,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::super::core::CoreChoice;
    use super::super::{Properties, ServerConfig};
    use super::*;
    use crate::extra::instances::Shared;

    /// A `level.dat` that names the version it was played in.
    fn level(path: &Path, version: &str) {
        let text = |key: &str, value: Tag| (key.as_bytes().to_vec(), value);
        let name = text("Name", Tag::String(nbt::encode(version)));
        let version = text("Version", Tag::Compound(vec![name]));
        let data = text("Data", Tag::Compound(vec![version]));
        std::fs::create_dir_all(path).unwrap();
        let file = std::fs::File::create(path.join("level.dat")).unwrap();
        let mut gz = flate2::write::GzEncoder::new(file, Default::default());
        gz.write_all(&nbt::write(b"", &vec![data])).unwrap();
        gz.finish().unwrap();
    }

    #[tokio::test]
    async fn a_world_is_replaced_and_newer_refused() {
        let temp = tempfile::tempdir().unwrap();
        let versions = temp.path().join("versions");
        for (id, time) in [("1.20.1", "2023-06-12"), ("1.21.1", "2024-08-08")] {
            let dir = versions.join(id);
            std::fs::create_dir_all(&dir).unwrap();
            let json = serde_json::json!({"id": id, "releaseTime": time});
            std::fs::write(dir.join(format!("{id}.json")), json.to_string()).unwrap();
        }
        let context = Context {
            shared: Shared {
                versions,
                assets: temp.path().join("assets"),
                libs: temp.path().join("libs"),
                runtime: temp.path().join("runtime"),
                offline: true,
            },
            sources: Default::default(),
        };
        let servers = Servers::at(temp.path().join("servers"));
        let config = ServerConfig::new("1.20.1");
        let core = CoreChoice::new(ServerCore::Paper, None);
        let server = servers
            .create_with_core("my", &config, &Properties::new_server(), &core)
            .unwrap();
        level(&server.dir.join("world"), "1.20.1");
        std::fs::create_dir_all(server.dir.join("world_nether/DIM-1/region")).unwrap();
        std::fs::write(server.dir.join("world_nether/DIM-1/region/old"), "x").unwrap();

        let source = temp.path().join("new");
        level(&source, "1.21.1");
        for file in ["DIM-1/region/nether", "region/over"] {
            let path = source.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        let import = |allow| servers.import_world_from(Some(&context), "my", &source, allow);
        assert!(matches!(
            import(false).await,
            Err(ServerError::NewerWorld { .. })
        ));
        assert!(!server.dir.join("world/region").exists());

        let done = import(true).await.unwrap();
        assert!(done.version_checked);
        assert_eq!(done.world_version.as_deref(), Some("1.21.1"));
        assert_eq!(done.backup.unwrap().reason, BackupReason::Import);
        assert!(server.dir.join("world/region/over").is_file());
        assert!(!server.dir.join("world/DIM-1").exists());
        let nether = server.dir.join("world_nether");
        assert!(nether.join("DIM-1/region/nether").is_file());
        assert!(nether.join("level.dat").is_file());
        assert!(!nether.join("DIM-1/region/old").exists());
        assert!(!server.dir.join("world_the_end").exists());
    }
}
