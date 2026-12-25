//! The files a server needs: `server.jar` from Mojang and Java.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::error::ServerError;
use super::state::{STATE_DIR, read_json, write_json};
use super::store::{Server, Servers};
use crate::core::config::Paths;
use crate::core::download::{Hashes, Policy, fetch};
use crate::core::java::{JavaRequirement, required_java};
use crate::core::version::install::InstallEvent;
use crate::extra::instances::{PlayEvent, Shared, chosen_java};
use crate::extra::resman::worlds::{BackupInfo, BackupOptions, BackupReason};

pub(super) const JAR: &str = "server.jar";
const INSTALLED: &str = "installed.json";
/// In the directory of the background process, which is not that of the server.
const LOG_CONFIG: &str = "log4j2.xml";

#[derive(Debug)]
#[non_exhaustive]
pub enum ServerEvent {
    DownloadingServer {
        version: String,
        bytes: Option<u64>,
    },
    InstallingJava {
        major: u32,
    },
    /// Stage and progress of installing Java.
    Install(InstallEvent),
}

/// Which `server.jar` is there, so that it is not downloaded again.
#[derive(Debug, Serialize, Deserialize)]
struct Installed {
    version: String,
    sha1: String,
    java_component: String,
    java_major: u32,
    /// Whether it needs [`LOG_CONFIG`].
    #[serde(default)]
    log_config: bool,
    /// When the version came out, as Mojang writes it.
    #[serde(default)]
    release_time: String,
}

/// What Mojang gives servers of 1.7 to 1.16.5 against Log4Shell, with which a chat
/// message could run a program: the address and the SHA-1. Later versions have a
/// property for it, see [`Server::command`], or are not affected.
fn log_config(release_time: &str) -> Option<(&'static str, &'static str)> {
    // The dates begin with the year, so they are in the order of their text. The
    // first is before the first version with Log4j, the second of a newer Log4j
    if !("2013-09-01".."2021-06-08").contains(&release_time) {
        None
    } else if release_time < "2017-04-12" {
        Some((
            "https://launcher.mojang.com/v1/objects/4bb89a97a66f350bc9f73b3ca8509632682aea2e/log4j2_17-111.xml",
            "4bb89a97a66f350bc9f73b3ca8509632682aea2e",
        ))
    } else {
        Some((
            "https://launcher.mojang.com/v1/objects/02937d122c86ce73319ef9975b58896fc1b491d1/log4j2_112-116.xml",
            "02937d122c86ce73319ef9975b58896fc1b491d1",
        ))
    }
}

impl Installed {
    fn read(server: &Server) -> Option<Self> {
        read_json(&server.state_file(INSTALLED))
    }

    /// The part of the version description that names its Java.
    fn java(&self) -> Value {
        json!({"javaVersion": {
            "component": self.java_component,
            "majorVersion": self.java_major,
        }})
    }
}

/// The directories where servers and instances find the same Java.
fn shared() -> Result<Shared, ServerError> {
    let paths = Paths::load()?;
    Ok(Shared {
        versions: paths.versions_pathbuf(),
        assets: paths.assets_pathbuf(),
        libs: paths.libs_pathbuf(),
        runtime: paths.runtime_pathbuf(),
        offline: false,
    })
}

/// The Java of the settings, if they name one.
fn own_java(server: &Server, runtime: &Path) -> Result<Option<PathBuf>, ServerError> {
    let Some(java) = &server.config.java else {
        return Ok(None);
    };
    let path = chosen_java(java, runtime)?;
    if path.components().count() > 1 && !path.is_file() {
        return Err(ServerError::Java(format!(
            "{} does not exist",
            path.display()
        )));
    }
    Ok(Some(path))
}

/// The description of a version: the installed one, else that of Mojang.
async fn description(versions: &Path, id: &str) -> Result<Value, ServerError> {
    let installed = versions.join(id).join(format!("{id}.json"));
    if let Some(json) = read_json::<Value>(&installed)
        && json["id"] == id
    {
        return Ok(json);
    }
    let text = crate::core::version::get_version_json(id.to_string())
        .await
        .map_err(ServerError::Version)?;
    serde_json::from_str(&text).map_err(|e| ServerError::Version(e.into()))
}

/// Downloaded and checked, not yet in place.
struct Staged {
    installed: Installed,
    jar: tempfile::TempPath,
    log_config: Option<tempfile::TempPath>,
}

impl Staged {
    fn commit(self, server: &Server) -> Result<(), ServerError> {
        if let Some(temp) = self.log_config {
            let path = server.state_file(LOG_CONFIG);
            temp.persist(&path)
                .map_err(|e| ServerError::io(&path)(e.error))?;
        }
        let jar = server.dir.join(JAR);
        self.jar
            .persist(&jar)
            .map_err(|e| ServerError::io(&jar)(e.error))?;
        let path = server.state_file(INSTALLED);
        write_json(&path, &self.installed).map_err(ServerError::io(&path))
    }
}

async fn download(
    server: &Server,
    version: &str,
    versions: &Path,
    events: &(dyn Fn(ServerEvent) + Send + Sync),
) -> Result<Staged, ServerError> {
    let json = description(versions, version).await?;
    let file = &json["downloads"]["server"];
    let (Some(url), Some(sha1)) = (file["url"].as_str(), file["sha1"].as_str()) else {
        return Err(ServerError::NoServerFile(version.to_string()));
    };
    let size = file["size"].as_u64();
    events(ServerEvent::DownloadingServer {
        version: version.to_string(),
        bytes: size,
    });
    let hashes = Hashes {
        sha1: Some(sha1.to_string()),
        ..Hashes::default()
    };
    let (jar, bytes) = fetch(
        &Policy::default(),
        &[url.to_string()],
        &server.dir,
        false,
        &hashes,
    )
    .await
    .map_err(|e| ServerError::Download(e.to_string()))?;
    if size.is_some_and(|size| size != bytes) {
        return Err(ServerError::Download(format!(
            "expected {} bytes, got {bytes}",
            size.unwrap_or_default()
        )));
    }
    let release_time = json["releaseTime"].as_str().unwrap_or_default();
    let config = log_config(release_time);
    let log_config = match config {
        Some((url, sha1)) => {
            let path = server.state_file(LOG_CONFIG);
            let hashes = Hashes {
                sha1: Some(sha1.to_string()),
                ..Hashes::default()
            };
            let dir = path.parent().unwrap_or(&server.dir);
            std::fs::create_dir_all(dir).map_err(ServerError::io(dir))?;
            let urls = [url.to_string()];
            let (temp, _) = fetch(&Policy::default(), &urls, dir, false, &hashes)
                .await
                .map_err(|e| ServerError::Download(e.to_string()))?;
            Some(temp)
        }
        None => None,
    };
    let JavaRequirement { component, major } = required_java(&json);
    Ok(Staged {
        installed: Installed {
            version: version.to_string(),
            sha1: sha1.to_string(),
            java_component: component,
            java_major: major,
            log_config: config.is_some(),
            release_time: release_time.to_string(),
        },
        jar,
        log_config,
    })
}

async fn install_java(
    shared: &Shared,
    installed: &Installed,
    on_event: &(dyn Fn(ServerEvent) + Send + Sync),
) -> Result<(), ServerError> {
    // `clean` must not remove what is being installed
    let _lock = crate::core::dir_lock::shared(&[&shared.runtime]).await;
    shared
        .java(&installed.java(), &|event| match event {
            PlayEvent::InstallingJava { major } => {
                on_event(ServerEvent::InstallingJava { major });
            }
            PlayEvent::Install(event) => on_event(ServerEvent::Install(event)),
            _ => {}
        })
        .await?;
    Ok(())
}

/// When `version` came out; empty if nothing tells.
async fn release_time(server: &Server, version: &str) -> Result<String, ServerError> {
    if let Some(known) = Installed::read(server)
        && known.version == version
        && !known.release_time.is_empty()
    {
        return Ok(known.release_time);
    }
    let json = description(&shared()?.versions, version).await?;
    Ok(json["releaseTime"].as_str().unwrap_or_default().to_string())
}

/// What [`Servers::change_version`] did.
#[derive(Debug)]
#[non_exhaustive]
pub struct VersionChange {
    pub from: String,
    pub to: String,
    /// The world as it was, if there was one.
    pub backup: Option<BackupInfo>,
}

impl Servers {
    /// Gets `server.jar` of the chosen version and Java, if they are not there. Needs
    /// no network when they are.
    pub async fn install(
        &self,
        name: &str,
        on_event: impl Fn(ServerEvent) + Send + Sync,
    ) -> Result<(), ServerError> {
        let server = self.get(name)?;
        let shared = shared()?;
        // Before anything is downloaded
        let own = own_java(&server, &shared.runtime)?;
        let version = &server.config.version_id;
        let known = match Installed::read(&server) {
            Some(known)
                if known.version == *version
                    && (!known.log_config || server.state_file(LOG_CONFIG).is_file()) =>
            {
                let jar = server.dir.join(JAR);
                crate::core::version::install::cached(&jar, Some(&known.sha1))
                    .await
                    .then_some(known)
            }
            _ => None,
        };
        let staged = match known {
            Some(_) => None,
            None => Some(download(&server, version, &shared.versions, &on_event).await?),
        };
        if own.is_none()
            && let Some(installed) = known.as_ref().or(staged.as_ref().map(|s| &s.installed))
        {
            install_java(&shared, installed, &on_event).await?;
        }
        staged.map_or(Ok(()), |staged| staged.commit(&server))
    }

    /// Whether `version` is older than that of the server, going by when they came
    /// out. Also true if nothing tells.
    pub async fn is_downgrade(&self, name: &str, version: &str) -> Result<bool, ServerError> {
        let server = self.get(name)?;
        let current = &server.config.version_id;
        if current == version {
            return Ok(false);
        }
        let new = release_time(&server, version).await?;
        let old = release_time(&server, current).await?;
        // Both begin with the date and have the same form
        Ok(new.is_empty() || old.is_empty() || new < old)
    }

    /// Changes the Minecraft version of a stopped server: the world is backed up
    /// first, and `server.jar` and Java are installed at once. If anything fails
    /// the server stays as it was. A version that is not newer needs
    /// `allow_downgrade`.
    pub async fn change_version(
        &self,
        name: &str,
        version: &str,
        allow_downgrade: bool,
        on_event: impl Fn(ServerEvent) + Send + Sync,
    ) -> Result<VersionChange, ServerError> {
        let mut server = self.get(name)?;
        let from = server.config.version_id.clone();
        let change = |backup| VersionChange {
            from: from.clone(),
            to: version.to_string(),
            backup,
        };
        if from == version {
            return Ok(change(None));
        }
        let _stopped = self.stopped(&server)?;
        server.config.version_id = version.to_string();
        server.config.check()?;
        server.config.version_id = from.clone();
        if !allow_downgrade && self.is_downgrade(name, version).await? {
            return Err(ServerError::Downgrade {
                from,
                to: version.to_string(),
            });
        }
        let shared = shared()?;
        let own = own_java(&server, &shared.runtime)?;
        let staged = download(&server, version, &shared.versions, &on_event).await?;
        if own.is_none() {
            install_java(&shared, &staged.installed, &on_event).await?;
        }
        let worlds = server.worlds();
        worlds.recover();
        let world = server.world_name()?;
        let backup = if server.world()?.join("level.dat").is_file() {
            let options = BackupOptions {
                reason: BackupReason::Update,
                ..Default::default()
            };
            Some(worlds.backup(&world, &options)?)
        } else {
            None
        };
        staged.commit(&server)?;
        server.config.version_id = version.to_string();
        self.save(&server)?;
        Ok(change(backup))
    }
}

impl Server {
    /// When the installed version came out, if known.
    pub(super) fn installed_release_time(&self) -> Option<String> {
        Installed::read(self)
            .filter(|known| known.version == self.config.version_id)
            .map(|known| known.release_time)
            .filter(|time| !time.is_empty())
    }

    /// What starts it, from the files that are there.
    pub(super) fn command(&self) -> Result<(PathBuf, Vec<String>), ServerError> {
        let version = &self.config.version_id;
        let installed = Installed::read(self)
            .filter(|known| known.version == *version && self.dir.join(JAR).is_file())
            .ok_or_else(|| ServerError::NotInstalled(version.clone()))?;
        let shared = shared()?;
        let java = match own_java(self, &shared.runtime)? {
            Some(java) => java,
            None => shared.installed_java(&installed.java()),
        };
        let mut args = vec![
            format!("-Xmx{}", self.config.memory()?),
            // Log4Shell in 1.17 and 1.18; other versions do not know it
            "-Dlog4j2.formatMsgNoLookups=true".to_string(),
        ];
        if installed.log_config {
            // Without it the server would start unprotected
            if !self.state_file(LOG_CONFIG).is_file() {
                return Err(ServerError::NotInstalled(version.clone()));
            }
            // Java starts in the directory of the server
            args.push(format!(
                "-Dlog4j.configurationFile={STATE_DIR}/{LOG_CONFIG}"
            ));
        }
        args.extend(self.config.arguments()?);
        args.extend(["-jar", JAR, "nogui"].map(str::to_string));
        Ok((java, args))
    }
}

/// The Java that the servers of a directory run on: the chosen ones, and what the
/// installed versions ask for.
pub(crate) fn java_in_use(
    root: &Path,
) -> Result<(Vec<PathBuf>, Vec<JavaRequirement>), ServerError> {
    let servers = Servers::at(root);
    let (mut chosen, mut required) = (Vec::new(), Vec::new());
    for name in servers.names()? {
        let server = servers.get(&name)?;
        // Kept beside a chosen one: that may be given up again
        if let Some(known) = Installed::read(&server) {
            required.push(JavaRequirement {
                component: known.java_component,
                major: known.java_major,
            });
        }
        chosen.extend(server.config.java);
    }
    Ok((chosen, required))
}

#[cfg(test)]
mod tests {
    use super::log_config;

    #[test]
    fn servers_open_to_log4shell_get_the_file_of_mojang() {
        let file = |time| log_config(time).map(|(url, _)| url.rsplit('/').next().unwrap());
        for (time, expected) in [
            ("2012-03-29T22:00:00+00:00", None),                      // 1.2.5
            ("2013-10-25T13:00:00+00:00", Some("log4j2_17-111.xml")), // 1.7.2
            ("2016-12-21T09:29:12+00:00", Some("log4j2_17-111.xml")), // 1.11.2
            ("2017-06-02T13:50:27+00:00", Some("log4j2_112-116.xml")), // 1.12
            ("2021-01-14T16:05:32+00:00", Some("log4j2_112-116.xml")), // 1.16.5
            ("2021-06-08T11:00:40+00:00", None),                      // 1.17
            ("", None),
        ] {
            assert_eq!(file(time), expected, "{time}");
        }
    }
}
