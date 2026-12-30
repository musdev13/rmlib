//! One connection. Every call may wait for Discord: only for the thread of `presence`.

use std::io::{Error as IoError, Read, Write};
use std::path::{Path, PathBuf};

use discord_rich_presence::error::Error;
use discord_rich_presence::{DiscordIpc, DiscordIpcClient};
use serde_json::{Value, json};

use super::Activity;

const HANDSHAKE: u8 = 0;
const CLOSE: u8 = 2;
const PING: u8 = 3;
const LONGEST_ANSWER: usize = 64 * 1024;
const INVALID_APPLICATION: i64 = 4000;

pub(super) enum Failure {
    Gone,
    /// It does not know the application.
    Refused(String),
}

impl From<Error> for Failure {
    fn from(_: Error) -> Self {
        Self::Gone
    }
}

/// Only dropped: `close` of the crate waits on Windows until Discord has read all.
pub(super) struct Link(Box<dyn DiscordIpc>);

impl Link {
    pub(super) fn open(application: u64, channel: Option<&Path>) -> Result<Self, Failure> {
        let id = application.to_string();
        let mut ipc: Box<dyn DiscordIpc> = match channel {
            None => Box::new(DiscordIpcClient::new(&id)),
            Some(path) => Box::new(Channel {
                id: id.clone(),
                path: path.to_path_buf(),
                stream: None,
            }),
        };
        ipc.connect_ipc()?;
        // Not `connect` of the crate: it takes a refusal for a success
        ipc.send(json!({"v": 1, "client_id": id}), HANDSHAKE)?;
        let (kind, answer) = answer(ipc.as_mut())?;
        if kind != u32::from(CLOSE) {
            return Ok(Self(ipc));
        }
        if answer["code"].as_i64() != Some(INVALID_APPLICATION) {
            return Err(Failure::Gone);
        }
        let reason = answer["message"].as_str().filter(|text| !text.is_empty());
        Err(Failure::Refused(
            reason.unwrap_or("Invalid Client ID").to_string(),
        ))
    }

    // The answers are not read: a Discord that gives none would stop everything
    pub(super) fn show(&mut self, activity: Option<&Activity>) -> bool {
        match activity {
            Some(activity) => self.0.set_activity(activity.payload()),
            None => self.0.clear_activity(),
        }
        .is_ok()
    }

    pub(super) fn ping(&mut self) -> bool {
        self.0.send(json!({}), PING).is_ok()
    }
}

/// `recv` of the crate would take memory for any length it is told.
fn answer(ipc: &mut dyn DiscordIpc) -> Result<(u32, Value), Failure> {
    let mut header = [0; 8];
    ipc.read(&mut header)?;
    let [a, b, c, d, length @ ..] = header;
    let length = u32::from_le_bytes(length) as usize;
    if length > LONGEST_ANSWER {
        return Err(Failure::Gone);
    }
    let mut data = vec![0; length];
    ipc.read(&mut data)?;
    let answer = serde_json::from_slice(&data).map_err(|_| Failure::Gone)?;
    Ok((u32::from_le_bytes([a, b, c, d]), answer))
}

/// The crate only looks in its own places.
struct Channel {
    id: String,
    path: PathBuf,
    stream: Option<Stream>,
}

#[cfg(windows)]
type Stream = std::fs::File;
#[cfg(unix)]
type Stream = std::os::unix::net::UnixStream;

#[cfg(windows)]
fn dial(path: &Path) -> std::io::Result<Stream> {
    use std::path::{Component, Prefix};

    // A file by that name would be written over
    let pipe = path.components().next().is_some_and(|first| {
        matches!(first, Component::Prefix(p) if match p.kind() {
            Prefix::DeviceNS(name) | Prefix::Verbatim(name) => name.eq_ignore_ascii_case("pipe"),
            _ => false,
        })
    });
    if !pipe {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    std::fs::File::options().read(true).write(true).open(path)
}

#[cfg(unix)]
fn dial(path: &Path) -> std::io::Result<Stream> {
    Stream::connect(path)
}

impl Channel {
    fn stream(&mut self) -> Result<&mut Stream, Error> {
        self.stream.as_mut().ok_or(Error::NotConnected)
    }
}

impl DiscordIpc for Channel {
    fn get_client_id(&self) -> &str {
        &self.id
    }

    fn connect_ipc(&mut self) -> Result<(), Error> {
        let stream = dial(&self.path).map_err(|_: IoError| Error::IPCConnectionFailed)?;
        self.stream = Some(stream);
        Ok(())
    }

    fn write(&mut self, data: &[u8]) -> Result<(), Error> {
        self.stream()?.write_all(data).map_err(Error::WriteError)
    }

    fn read(&mut self, buffer: &mut [u8]) -> Result<(), Error> {
        self.stream()?.read_exact(buffer).map_err(Error::ReadError)
    }

    fn close(&mut self) -> Result<(), Error> {
        self.stream = None;
        Ok(())
    }
}
