//! What a running server has not taken up yet: `rml-host/started.json` keeps what
//! it was started with.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::error::ServerError;
use super::properties::is_secret_property;
use super::state::{HostLock, read_json, write_json};
use super::store::{Server, ServerConfig, Servers};

const STARTED: &str = "started.json";

/// What waits for a restart of a server.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PendingRestart {
    /// The next start takes everything up.
    NotRunning,
    /// It was started by a version of rml that kept no record.
    Unknown,
    /// Both are empty if nothing differs. Only names, never values.
    Changes {
        /// Keys of `server.properties`, sorted.
        properties: Vec<String>,
        /// Keys of `rml-server.json`: `version_id`, `ram`, `java`, `jvm_args` and
        /// `auto_restart`.
        settings: Vec<String>,
    },
}

#[derive(Serialize, Deserialize)]
struct Started {
    /// Of the Java that was started: a record of another one says nothing.
    pid: u32,
    /// Whether the keys that the server added itself are in `properties`.
    ready: bool,
    /// Secrets are kept as their SHA-256.
    properties: BTreeMap<String, String>,
    settings: BTreeMap<String, String>,
}

fn properties(server: &Server) -> Result<BTreeMap<String, String>, ServerError> {
    let properties = server.properties()?;
    Ok(properties
        .iter()
        .map(|(key, value)| {
            let value = match is_secret_property(key) {
                true => Sha256::digest(value)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect(),
                false => value.to_string(),
            };
            (key.to_string(), value)
        })
        .collect())
}

/// As they take effect: no memory size is the same as the default one.
fn settings(config: &ServerConfig) -> BTreeMap<String, String> {
    let ram = config.memory().ok().or_else(|| config.ram.clone());
    let java = config.java.as_ref().map(|java| java.to_string_lossy());
    [
        ("version_id", config.version_id.clone()),
        ("ram", ram.unwrap_or_default()),
        ("java", java.unwrap_or_default().into_owned()),
        ("jvm_args", config.jvm_args.clone().unwrap_or_default()),
        ("auto_restart", config.auto_restart.to_string()),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_string(), value))
    .collect()
}

/// Right after Java was started. A record that cannot be made is left out, which
/// reads as [`PendingRestart::Unknown`].
pub(super) fn record(server: &Server, pid: u32) {
    let path = server.state_file(STARTED);
    let _ = std::fs::remove_file(&path);
    if let Ok(properties) = properties(server) {
        let started = Started {
            pid,
            ready: false,
            properties,
            settings: settings(&server.config),
        };
        let _ = write_json(&path, &started);
    }
}

/// Once the world is loaded the server has written its defaults into the file.
pub(super) fn ready(server: &Server) {
    let path = server.state_file(STARTED);
    let (Some(mut started), Ok(now)) = (read_json::<Started>(&path), properties(server)) else {
        return;
    };
    if !started.ready {
        for (key, value) in now {
            started.properties.entry(key).or_insert(value);
        }
        started.ready = true;
        let _ = write_json(&path, &started);
    }
}

fn differing(
    before: &BTreeMap<String, String>,
    now: &BTreeMap<String, String>,
    added: bool,
) -> Vec<String> {
    let mut keys: Vec<String> = before
        .keys()
        .chain(now.keys().filter(|key| added && !before.contains_key(*key)))
        .filter(|key| before.get(*key) != now.get(*key))
        .cloned()
        .collect();
    keys.sort();
    keys
}

impl Servers {
    /// Which keys of `server.properties` and of the launch settings differ from those
    /// the running server was started with. A value that the server wrote itself,
    /// such as `white-list` after `/whitelist on`, differs too.
    pub fn pending_restart(&self, name: &str) -> Result<PendingRestart, ServerError> {
        let server = self.get(name)?;
        if !HostLock::held(&server.dir)? {
            return Ok(PendingRestart::NotRunning);
        }
        let status = self.status(name)?;
        if !status.state.is_active() {
            return Ok(PendingRestart::NotRunning);
        }
        let Some(started) = read_json::<Started>(&server.state_file(STARTED))
            .filter(|started| status.pid == Some(started.pid))
        else {
            return Ok(PendingRestart::Unknown);
        };
        Ok(PendingRestart::Changes {
            properties: differing(&started.properties, &properties(&server)?, started.ready),
            settings: differing(&started.settings, &settings(&server.config), true),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_record_holds_no_secret_and_takes_defaults() {
        let temp = tempfile::tempdir().unwrap();
        let servers = Servers::at(temp.path().join("servers"));
        let config = ServerConfig::new("1.21.1");
        let mut wanted = super::super::Properties::new_server();
        wanted.set("rcon.password", "hunter2");
        let server = servers.create("my", &config, &wanted).unwrap();
        std::fs::create_dir(server.state_file("")).unwrap();
        assert_eq!(
            servers.pending_restart("my").unwrap(),
            PendingRestart::NotRunning
        );

        record(&server, 7);
        let file = server.state_file(STARTED);
        assert!(!std::fs::read_to_string(&file).unwrap().contains("hunter2"));
        let before: Started = read_json(&file).unwrap();
        // What the server adds while it starts
        wanted.set("motd", "new");
        server.save_properties(&wanted).unwrap();
        let now = properties(&server).unwrap();
        assert!(differing(&before.properties, &now, false).is_empty());
        assert_eq!(differing(&before.properties, &now, true), ["motd"]);
        ready(&server);
        let after: Started = read_json(&file).unwrap();
        assert!(differing(&after.properties, &now, true).is_empty());

        wanted.set("rcon.password", "other");
        wanted.remove("online-mode");
        server.save_properties(&wanted).unwrap();
        let now = properties(&server).unwrap();
        assert_eq!(
            differing(&after.properties, &now, true),
            ["online-mode", "rcon.password"]
        );

        let mut changed = config.clone();
        changed.ram = Some("4".into());
        assert_eq!(settings(&config), settings(&changed));
        changed.ram = Some("8G".into());
        changed.jvm_args = Some("-Xss1M".into());
        assert_eq!(
            differing(&settings(&config), &settings(&changed), true),
            ["jvm_args", "ram"]
        );
    }
}
