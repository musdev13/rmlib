//! The whitelist, the operators and the bans. A running server changes them by its
//! own commands; of a stopped one entries can only be shown and removed, as adding
//! needs what only the server knows.

use std::net::IpAddr;
use std::path::Path;

use serde_json::Value;

use super::error::ServerError;
use super::state::HostLock;
use super::store::{Server, Servers};

/// The longest reason for a kick or a ban.
const REASON: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerList {
    Whitelist,
    Ops,
    Banned,
    BannedIps,
}

impl PlayerList {
    pub const ALL: [PlayerList; 4] = [Self::Whitelist, Self::Ops, Self::Banned, Self::BannedIps];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Whitelist => "whitelist",
            Self::Ops => "ops",
            Self::Banned => "banned",
            Self::BannedIps => "banned-ips",
        }
    }

    /// The file since 1.7.6 and that before.
    fn files(self) -> (&'static str, &'static str) {
        match self {
            Self::Whitelist => ("whitelist.json", "white-list.txt"),
            Self::Ops => ("ops.json", "ops.txt"),
            Self::Banned => ("banned-players.json", "banned-players.txt"),
            Self::BannedIps => ("banned-ips.json", "banned-ips.txt"),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::BannedIps => "ip",
            _ => "name",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlayerEntry {
    /// The name of a player, or an address.
    pub name: String,
    /// The reason of a ban, the level of an operator; may be empty.
    pub note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerAction {
    Kick,
    Ban,
    Pardon,
    BanIp,
    PardonIp,
    Op,
    Deop,
    WhitelistAdd,
    WhitelistRemove,
    WhitelistOn,
    WhitelistOff,
}

/// What [`Servers::player_action`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerDone {
    /// A running server was told; its answer comes after this line, see
    /// [`super::ServerClient::lines`].
    Sent(u64),
    /// The entry was removed from the file of a stopped server.
    Removed,
}

/// A name as accounts have them: nothing else can be typed through it.
fn player_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl PlayerAction {
    fn words(self) -> &'static str {
        match self {
            Self::Kick => "kick",
            Self::Ban => "ban",
            Self::Pardon => "pardon",
            Self::BanIp => "ban-ip",
            Self::PardonIp => "pardon-ip",
            Self::Op => "op",
            Self::Deop => "deop",
            Self::WhitelistAdd => "whitelist add",
            Self::WhitelistRemove => "whitelist remove",
            Self::WhitelistOn => "whitelist on",
            Self::WhitelistOff => "whitelist off",
        }
    }

    /// Whether it takes a player or an address.
    pub fn needs_who(self) -> bool {
        !matches!(self, Self::WhitelistOn | Self::WhitelistOff)
    }

    /// The list it takes an entry out of.
    pub fn removes(self) -> Option<PlayerList> {
        match self {
            Self::Pardon => Some(PlayerList::Banned),
            Self::PardonIp => Some(PlayerList::BannedIps),
            Self::Deop => Some(PlayerList::Ops),
            Self::WhitelistRemove => Some(PlayerList::Whitelist),
            _ => None,
        }
    }

    /// The command for the console, from a checked name and reason.
    fn command(self, who: Option<&str>, reason: Option<&str>) -> Result<String, ServerError> {
        let refused = |text: String| Err(ServerError::Refused(text));
        let mut command = self.words().to_string();
        match who {
            None if self.needs_who() => {
                return refused(format!("{command}: name a player"));
            }
            Some(_) if !self.needs_who() => {
                return refused(format!("{command} takes no player"));
            }
            None => {}
            Some(who) => {
                let address = who.parse::<IpAddr>().is_ok();
                let fits = match self {
                    Self::PardonIp => address,
                    Self::BanIp => address || player_name(who),
                    _ => player_name(who),
                };
                if !fits {
                    let wanted = match self {
                        Self::PardonIp => "an IP address",
                        Self::BanIp => "an IP address or a player name",
                        _ => "a player name: up to 16 letters, digits and _",
                    };
                    return refused(format!("{who:?} is not {wanted}"));
                }
                command = format!("{command} {who}");
            }
        }
        let reason = reason.map(str::trim).filter(|reason| !reason.is_empty());
        if let Some(reason) = reason {
            if !matches!(self, Self::Kick | Self::Ban | Self::BanIp) {
                return refused("only a kick or a ban has a reason".into());
            }
            // `@a` in a message would be replaced by the names of players
            if reason.chars().count() > REASON
                || reason.chars().any(|c| c.is_control() || "@§".contains(c))
            {
                return refused(format!(
                    "a reason is one line of at most {REASON} characters without @ and §"
                ));
            }
            command = format!("{command} {reason}");
        }
        Ok(command)
    }
}

fn read_text(path: &Path) -> Result<Option<String>, ServerError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ServerError::io(path)(e)),
    }
}

fn json_list(path: &Path, text: &str) -> Result<Vec<Value>, ServerError> {
    serde_json::from_str(text).map_err(|source| ServerError::Json {
        path: path.to_path_buf(),
        source,
    })
}

/// `name|date|source|expires|reason`, or the name alone; `#` starts a comment.
fn old_entry(line: &str) -> Option<PlayerEntry> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let mut fields = line.split('|');
    Some(PlayerEntry {
        name: fields.next()?.trim().to_string(),
        note: fields.nth(3).unwrap_or_default().to_string(),
    })
}

impl Server {
    /// The entries of one list, from the file of the version: empty without one.
    pub fn players(&self, list: PlayerList) -> Result<Vec<PlayerEntry>, ServerError> {
        let (json, old) = list.files();
        let path = self.dir.join(json);
        if let Some(text) = read_text(&path)? {
            let entries = json_list(&path, &text)?.into_iter().filter_map(|entry| {
                let note = match list {
                    PlayerList::Ops => entry["level"].as_u64().map(|l| format!("level {l}")),
                    _ => entry["reason"].as_str().map(str::to_string),
                };
                Some(PlayerEntry {
                    name: entry[list.key()].as_str()?.to_string(),
                    note: note.unwrap_or_default(),
                })
            });
            return Ok(entries.collect());
        }
        let text = read_text(&self.dir.join(old))?.unwrap_or_default();
        Ok(text.lines().filter_map(old_entry).collect())
    }

    /// Whether there was such an entry. Everything else stays in the file.
    fn remove_player(&self, list: PlayerList, who: &str) -> Result<bool, ServerError> {
        let (json, old) = list.files();
        let is = |name: &str| name.eq_ignore_ascii_case(who);
        let mut path = self.dir.join(json);
        let (text, removed) = if let Some(text) = read_text(&path)? {
            let mut entries = json_list(&path, &text)?;
            let before = entries.len();
            entries.retain(|entry| !entry[list.key()].as_str().is_some_and(is));
            let text =
                serde_json::to_string_pretty(&entries).map_err(|source| ServerError::Json {
                    path: path.clone(),
                    source,
                })?;
            (text.into_bytes(), entries.len() != before)
        } else {
            path = self.dir.join(old);
            let Some(bytes) = std::fs::read(&path).ok() else {
                return Ok(false);
            };
            let lines: Vec<&[u8]> = bytes.split_inclusive(|b| *b == b'\n').collect();
            let kept: Vec<&[u8]> = lines
                .iter()
                .copied()
                .filter(|line| {
                    !old_entry(&String::from_utf8_lossy(line)).is_some_and(|e| is(&e.name))
                })
                .collect();
            (kept.concat(), kept.len() != lines.len())
        };
        if removed {
            musutils::fs::write_atomic(&path, text).map_err(ServerError::io(&path))?;
        }
        Ok(removed)
    }
}

impl Servers {
    /// Does something with a player: a running server is told by its command, the
    /// lists of a stopped one only lose entries.
    pub fn player_action(
        &self,
        name: &str,
        action: PlayerAction,
        who: Option<&str>,
        reason: Option<&str>,
    ) -> Result<PlayerDone, ServerError> {
        let server = self.get(name)?;
        if HostLock::held(&server.dir)? {
            let command = action.command(who, reason)?;
            match self.connect(name) {
                Err(ServerError::NotRunning(_)) => {}
                client => return client?.send(&command).map(PlayerDone::Sent),
            }
        }
        let Some((list, who)) = action.removes().zip(who) else {
            let how = match action {
                PlayerAction::WhitelistOn | PlayerAction::WhitelistOff => {
                    "change the setting white-list"
                }
                _ => "start it first",
            };
            return Err(ServerError::Refused(format!(
                "server '{name}' is not running: {how}"
            )));
        };
        let _stopped = self.stopped(&server)?;
        if server.remove_player(list, who)? {
            Ok(PlayerDone::Removed)
        } else {
            Err(ServerError::Refused(format!(
                "{who:?} is not in the list {}",
                list.as_str()
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::store::ServerConfig;
    use super::*;

    #[test]
    fn nothing_else_is_typed_through_a_name_or_a_reason() {
        use PlayerAction::*;
        let ok = |action: PlayerAction, who, reason| action.command(who, reason).unwrap();
        assert_eq!(
            ok(Kick, Some("Steve_1"), Some(" bye all ")),
            "kick Steve_1 bye all"
        );
        assert_eq!(ok(WhitelistAdd, Some("Alex"), None), "whitelist add Alex");
        assert_eq!(
            ok(PardonIp, Some("10.0.0.1"), Some("")),
            "pardon-ip 10.0.0.1"
        );
        assert_eq!(ok(WhitelistOff, None, None), "whitelist off");
        for name in [
            "",
            "a b",
            "@a",
            "a\nstop",
            "Steve;",
            "-x",
            "§a",
            "aaaaaaaaaaaaaaaaa",
        ] {
            assert!(Op.command(Some(name), None).is_err(), "{name:?}");
        }
        for reason in ["a\nop me", "a\rb", "hi @a", "§4red", &"x".repeat(201)] {
            assert!(
                Ban.command(Some("Alex"), Some(reason)).is_err(),
                "{reason:?}"
            );
        }
        assert!(PardonIp.command(Some("Alex"), None).is_err());
        assert!(Op.command(Some("Alex"), Some("why")).is_err());
        assert!(Op.command(None, None).is_err());
        assert!(WhitelistOn.command(Some("Alex"), None).is_err());
    }

    #[test]
    fn lists_of_old_and_new_versions_are_read_and_shortened() {
        let temp = tempfile::tempdir().unwrap();
        let servers = Servers::at(temp.path());
        let config = ServerConfig::new("1.21.1");
        let server = servers
            .create("my", &config, &super::super::Properties::new_server())
            .unwrap();
        let write = |name: &str, text: &str| std::fs::write(server.dir.join(name), text).unwrap();
        let names = |list| -> Vec<String> {
            let found = server.players(list).unwrap();
            found.into_iter().map(|e| e.name).collect()
        };
        assert!(names(PlayerList::Ops).is_empty());

        write("white-list.txt", "# mine\r\nAlex\r\nSteve\r\n");
        write(
            "banned-players.txt",
            "# victims\nGrief|2012-01-01|(Unknown)|Forever|broke it\n",
        );
        assert_eq!(names(PlayerList::Whitelist), ["Alex", "Steve"]);
        assert_eq!(
            server.players(PlayerList::Banned).unwrap()[0].note,
            "broke it"
        );
        let remove = |action, who: &str| servers.player_action("my", action, Some(who), None);
        assert_eq!(
            remove(PlayerAction::WhitelistRemove, "alex").unwrap(),
            PlayerDone::Removed
        );
        assert_eq!(
            std::fs::read_to_string(server.dir.join("white-list.txt")).unwrap(),
            "# mine\r\nSteve\r\n"
        );

        write(
            "ops.json",
            r#"[{"name":"Alex","level":4,"later":true},{"name":"Steve","later":[1]}]"#,
        );
        write("banned-ips.json", r#"[{"ip":"10.0.0.1","reason":"why"}]"#);
        assert_eq!(server.players(PlayerList::Ops).unwrap()[0].note, "level 4");
        remove(PlayerAction::Deop, "Alex").unwrap();
        let ops: Value =
            serde_json::from_slice(&std::fs::read(server.dir.join("ops.json")).unwrap()).unwrap();
        assert_eq!(ops, serde_json::json!([{"name": "Steve", "later": [1]}]));
        remove(PlayerAction::PardonIp, "10.0.0.1").unwrap();
        assert!(names(PlayerList::BannedIps).is_empty());
        assert!(remove(PlayerAction::Deop, "Nobody").is_err());
        // Adding needs the server
        let error = remove(PlayerAction::Op, "Alex").unwrap_err();
        assert!(error.to_string().contains("start it first"), "{error}");
    }
}
