//! Renaming and copying a stopped server.

use std::collections::HashSet;
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;

use super::error::ServerError;
use super::properties::Properties;
use super::state::STATE_DIR;
use super::store::{PROPERTIES_FILE, Server, Servers};
use crate::extra::instances::copy_tree;

/// What in `rml-host` is of a process.
const OF_PROCESS: [&str; 6] = [
    "lock",
    "busy",
    "control.json",
    "java.json",
    "last.json",
    "started.json",
];
const LOGS: [&str; 4] = [
    "logs",
    "rml-console.log",
    "rml-console.1.log",
    "rml-backups",
];

fn left_out(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let parent = path.parent().unwrap_or(Path::new(""));
    name == "session.lock"
        || (parent == Path::new("") && (LOGS.contains(&name.as_ref()) || name.starts_with(".rml-")))
        || (parent == Path::new(STATE_DIR) && OF_PROCESS.contains(&name.as_ref()))
}

impl Servers {
    /// A port that no server here is set to and that nothing listens on.
    pub(super) fn free_port(&self) -> Result<u16, ServerError> {
        let taken: HashSet<u16> = self
            .names()?
            .iter()
            .filter_map(|name| self.get(name).ok()?.properties().ok()?.port().ok())
            .collect();
        (25565..=u16::MAX)
            .find(|port| {
                !taken.contains(port) && TcpListener::bind((Ipv4Addr::UNSPECIFIED, *port)).is_ok()
            })
            .ok_or_else(|| ServerError::InvalidSettings("there is no free port".into()))
    }

    /// Gives a stopped server another name, also one that differs only in case.
    pub fn rename(&self, name: &str, new_name: &str) -> Result<Server, ServerError> {
        let server = self.get(name)?;
        let target = self.dir(new_name)?;
        if name == new_name {
            return Ok(server);
        }
        let only_case = name.to_lowercase() == new_name.to_lowercase();
        if !only_case {
            self.check_free(new_name)?;
        }
        let held = self.stopped(&server)?;
        // Where case counts, another may be there
        let other = target.symlink_metadata().is_ok()
            && (!only_case
                || std::fs::read_dir(self.root())
                    .is_ok_and(|entries| entries.flatten().any(|e| e.file_name() == new_name)));
        if other {
            return Err(ServerError::AlreadyExists(new_name.to_string()));
        }
        // Windows does not rename a directory with an open file
        let held = cfg!(unix).then_some(held);
        crate::core::rename::rename_dir(&server.dir, &target)
            .map_err(ServerError::io(&server.dir))?;
        drop(held);
        self.get(new_name)
    }

    /// Copies a stopped server, with a port of its own and without its logs and
    /// backups. Links stay links to the same places, so one whose world is a link is
    /// refused: two servers would write into the same world.
    pub fn clone_server(&self, name: &str, new_name: &str) -> Result<Server, ServerError> {
        let server = self.get(name)?;
        self.check_free(new_name)?;
        let _stopped = self.stopped(&server)?;
        let world = server.world_name()?;
        for suffix in ["", "_nether", "_the_end"] {
            let dir = server.dir.join(format!("{world}{suffix}"));
            if dir.is_symlink() {
                return Err(ServerError::InvalidSettings(format!(
                    "the world {} is a link: a copy would share it with this server",
                    dir.display()
                )));
            }
        }
        let staging = self.staging()?;
        let from = server
            .dir
            .canonicalize()
            .map_err(ServerError::io(&server.dir))?;
        let root = self
            .root()
            .canonicalize()
            .map_err(ServerError::io(self.root()))?;
        if root.starts_with(&from) {
            return Err(ServerError::InvalidSettings(format!(
                "{} holds the servers directory and cannot be copied",
                server.dir.display()
            )));
        }
        copy_tree(
            &from,
            &server.dir,
            staging.path(),
            &root.join(new_name),
            Path::new(""),
            &left_out,
        )?;
        let file = staging.path().join(PROPERTIES_FILE);
        let mut properties = Properties::read(&file)?;
        let old = server.properties()?.port().ok();
        let port = self.free_port()?.to_string();
        let query = properties.get("query.port").and_then(|p| p.parse().ok());
        if query.is_some() && query == old {
            properties.set("query.port", &port);
        }
        properties.set("server-port", &port);
        properties.write(&file)?;
        self.commit(staging, new_name)
    }
}

#[cfg(test)]
mod tests {
    use super::super::ServerConfig;
    use super::*;

    fn write(dir: &Path, file: &str) {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }

    #[test]
    fn renamed_and_cloned_with_a_port_of_its_own() {
        let temp = tempfile::tempdir().unwrap();
        let servers = Servers::at(temp.path().join("servers"));
        let config = ServerConfig::new("1.21.1");
        let properties = Properties::new_server();
        let one = servers.create("one", &config, &properties).unwrap();
        servers.create("two", &config, &properties).unwrap();
        let left = [
            "world/session.lock",
            "logs/latest.log",
            "rml-console.log",
            "rml-backups/worlds/world/a.zip",
            "rml-host/java.json.old",
            "rml-host/last.json",
            "rml-host/started.json",
        ];
        for file in
            left.into_iter()
                .chain(["world/level.dat", "mods/logs", "rml-host/installed.json"])
        {
            write(&one.dir, file);
        }

        let copy = servers.clone_server("one", "copy").unwrap();
        let port = copy.properties().unwrap().port().unwrap();
        assert_ne!(port, one.properties().unwrap().port().unwrap());
        for file in ["world/level.dat", "mods/logs", "rml-host/installed.json"] {
            assert!(copy.dir.join(file).is_file(), "{file}");
        }
        for file in left.into_iter().filter(|f| !f.ends_with(".old")) {
            assert!(!copy.dir.join(file).exists(), "{file}");
        }
        assert!(matches!(
            servers.clone_server("one", "TWO"),
            Err(ServerError::AlreadyExists(_))
        ));

        assert!(matches!(
            servers.rename("one", "Two"),
            Err(ServerError::AlreadyExists(_))
        ));
        assert!(matches!(
            servers.rename("one", "a/b"),
            Err(ServerError::InvalidName { .. })
        ));
        assert_eq!(servers.rename("one", "One").unwrap().name, "One");
        assert_eq!(servers.rename("One", "three").unwrap().name, "three");
        assert_eq!(servers.names().unwrap(), ["copy", "three", "two"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_world_is_not_shared_with_a_copy() {
        let temp = tempfile::tempdir().unwrap();
        let servers = Servers::at(temp.path().join("servers"));
        let config = ServerConfig::new("1.21.1");
        let one = servers
            .create("one", &config, &Properties::new_server())
            .unwrap();
        let elsewhere = temp.path().join("elsewhere");
        write(&elsewhere, "level.dat");
        std::os::unix::fs::symlink(&elsewhere, one.dir.join("world")).unwrap();
        assert!(servers.clone_server("one", "copy").is_err());
        assert_eq!(servers.names().unwrap(), ["one"]);
    }
}
