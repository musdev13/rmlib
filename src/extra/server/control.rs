//! How others talk to the background process: TCP on 127.0.0.1, on a port the
//! system chooses. The port and a random key are in `control.json`, which only the
//! owner can read.
//!
//! A connection carries one request and one answer, each a line of JSON:
//! `{"key": "...", "op": "status"}` gives `{"ok": true, ...}` or
//! `{"ok": false, "error": "..."}`. The operations are those of [`Op`].

use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;

use super::console::Console;
use super::state::ServerStatus;
use crate::extra::resman::worlds::Worlds;

/// How long a client may take to send its request, and to take the answer.
const CLIENT_TIME: Duration = Duration::from_secs(5);
const MAX_REQUEST: u64 = 32 * 1024;
/// The longest time to wait for new lines.
pub(super) const MAX_WAIT: Duration = Duration::from_secs(20);

/// `control.json`
#[derive(Serialize, Deserialize)]
pub(super) struct Access {
    pub port: u16,
    pub key: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(super) enum Op {
    /// Answers with a [`ServerStatus`].
    Status,
    /// Types a line; answers with the number of the last line before it.
    Send { command: String },
    /// Asks the server to save and end. The answer does not wait for that.
    Stop,
    /// Ends Java at once.
    Kill,
    /// Pauses saving, backs up the world and saves again; answers when done.
    /// `wait` is how long, in milliseconds, the server may take to save.
    Backup {
        #[serde(default)]
        keep: Option<u32>,
        #[serde(default)]
        wait: u64,
    },
    /// The lines after number `after`; waits up to `wait` milliseconds for the first.
    Lines {
        #[serde(default)]
        after: u64,
        #[serde(default)]
        wait: u64,
    },
}

pub(super) enum Order {
    Stop,
    Kill,
}

/// What clients see of the server.
pub(super) struct Host {
    inner: Mutex<Inner>,
    /// Told of every new line and state.
    changed: watch::Sender<()>,
    orders: mpsc::Sender<Order>,
    key: String,
    /// The world, for backups.
    pub world: (Worlds, String),
    /// Whether `save-all` takes `flush`.
    pub flush: bool,
    /// Held while saving is paused.
    pub pause: tokio::sync::Mutex<()>,
}

pub(super) struct Inner {
    pub status: ServerStatus,
    pub console: Console,
    /// The input of Java while it runs.
    pub input: Option<mpsc::Sender<String>>,
}

impl Host {
    pub fn new(
        status: ServerStatus,
        console: Console,
        orders: mpsc::Sender<Order>,
        world: (Worlds, String),
        flush: bool,
    ) -> io::Result<Self> {
        Ok(Self {
            inner: Mutex::new(Inner {
                status,
                console,
                input: None,
            }),
            changed: watch::Sender::new(()),
            orders,
            key: random_key()?,
            world,
            flush,
            pause: tokio::sync::Mutex::new(()),
        })
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn update(&self, change: impl FnOnce(&mut Inner)) {
        change(&mut self.lock());
        self.changed.send_replace(());
    }

    fn send(&self, command: &str) -> Result<Value, String> {
        check_command(command)?;
        let mut inner = self.lock();
        let before = inner.console.last();
        let Some(input) = &inner.input else {
            return Err("the server is not running now".into());
        };
        if matches!(command.trim(), "stop" | "/stop") {
            // Else it would look like the server ended by itself
            let _ = self.orders.try_send(Order::Stop);
        } else if input.try_send(command.to_string()).is_err() {
            return Err("the server does not read its commands".into());
        }
        inner.console.push(format!("> {command}"));
        drop(inner);
        self.changed.send_replace(());
        Ok(json!({"cursor": before}))
    }

    pub(super) async fn lines(&self, after: u64, wait: Duration) -> Value {
        let mut changed = self.changed.subscribe();
        let until = tokio::time::Instant::now() + wait.min(MAX_WAIT);
        loop {
            changed.borrow_and_update();
            let (found, state) = {
                let inner = self.lock();
                (inner.console.after(after), inner.status.state)
            };
            let over = !state.is_active();
            if !found.lines.is_empty()
                || over
                || !matches!(
                    tokio::time::timeout_at(until, changed.changed()).await,
                    Ok(Ok(()))
                )
            {
                return json!({
                    "lines": found.lines,
                    "next": found.next,
                    "skipped": found.skipped,
                    "state": state,
                });
            }
        }
    }

    async fn answer(&self, request: &[u8]) -> Result<Value, String> {
        let request: Value =
            serde_json::from_slice(request).map_err(|_| "the request is not JSON")?;
        if !same(request["key"].as_str().unwrap_or_default(), &self.key) {
            return Err("wrong or missing key".into());
        }
        match Op::deserialize(&request).map_err(|e| format!("unknown request: {e}"))? {
            Op::Status => serde_json::to_value(&self.lock().status).map_err(|e| e.to_string()),
            Op::Send { command } => self.send(&command),
            Op::Backup { keep, wait } => {
                let done = self.backup(keep, Duration::from_millis(wait)).await?;
                serde_json::to_value(done).map_err(|e| e.to_string())
            }
            Op::Lines { after, wait } => Ok(self.lines(after, Duration::from_millis(wait)).await),
            // If the queue is full, one of these is in it already
            Op::Stop => {
                let _ = self.orders.try_send(Order::Stop);
                Ok(json!({}))
            }
            Op::Kill => {
                let _ = self.orders.try_send(Order::Kill);
                Ok(json!({}))
            }
        }
    }

    async fn serve(&self, mut stream: TcpStream) -> io::Result<()> {
        let request = timeout(CLIENT_TIME, read_request(&mut stream)).await??;
        let mut answer = match self.answer(&request).await {
            Ok(mut answer) => {
                answer["ok"] = true.into();
                answer
            }
            Err(error) => json!({"ok": false, "error": error}),
        }
        .to_string();
        answer.push('\n');
        timeout(CLIENT_TIME, async {
            stream.write_all(answer.as_bytes()).await?;
            stream.shutdown().await
        })
        .await?
    }

    /// Every client has its own task, so a slow one is in nobody's way.
    pub async fn listen(self: Arc<Self>, listener: TcpListener) {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let host = Arc::clone(&self);
                    tokio::spawn(async move { host.serve(stream).await });
                }
                // Too many open files: some will be closed
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    }
}

async fn read_request(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut request = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let read = stream.read(&mut buffer).await?;
        let part = &buffer[..read];
        if let Some(end) = part.iter().position(|b| *b == b'\n') {
            request.extend_from_slice(&part[..end]);
            return Ok(request);
        }
        request.extend_from_slice(part);
        if read == 0 || request.len() as u64 > MAX_REQUEST {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
}

/// A command is one line: a line end in it would start another one.
pub(super) fn check_command(command: &str) -> Result<(), String> {
    if command.trim().is_empty() {
        Err("the command is empty".into())
    } else if command.chars().any(char::is_control) {
        Err("a command cannot have line ends or control characters".into())
    } else if command.len() as u64 > MAX_REQUEST / 8 {
        Err("the command is too long".into())
    } else {
        Ok(())
    }
}

/// Compares in a time that does not depend on where they differ.
fn same(given: &str, key: &str) -> bool {
    let differ = given
        .bytes()
        .zip(key.bytes())
        .fold(0, |differ, (a, b)| std::hint::black_box(differ | (a ^ b)));
    given.len() == key.len() && differ == 0
}

fn random_key() -> io::Result<String> {
    let mut bytes = [0; 32];
    random(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(not(windows))]
fn random(bytes: &mut [u8]) -> io::Result<()> {
    io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, bytes)
}

#[cfg(windows)]
fn random(bytes: &mut [u8]) -> io::Result<()> {
    use windows_sys::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    // SAFETY: the buffer has the given length and outlives the call
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::other("no random numbers from the system"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_commands() {
        let key = random_key().unwrap();
        assert_eq!(key.len(), 64);
        assert_ne!(key, random_key().unwrap());
        assert!(same(&key, &key));
        for wrong in ["", &key[1..], &format!("{key}0"), &"0".repeat(64)] {
            assert!(!same(wrong, &key));
        }
        assert!(check_command("say привет").is_ok());
        for bad in ["", "  ", "a\nstop", "a\rb", "a\0", "\u{1b}[2J", "a\u{85}b"] {
            assert!(check_command(bad).is_err(), "{bad:?}");
        }
        assert!(check_command(&"x".repeat(5000)).is_err());
    }
}
