//! A pretended Discord on a channel of its own: a test must never reach the real one.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::oneshot;

pub const HANDSHAKE: u32 = 0;
pub const FRAME: u32 = 1;
pub const CLOSE: u32 = 2;
pub const PING: u32 = 3;
const PONG: u32 = 4;

#[derive(Debug, PartialEq)]
pub enum Event {
    Connected,
    Got(u32, Value),
    Closed,
}

#[derive(Clone)]
pub enum Manner {
    Answers,
    /// Takes the connection and does nothing with it, as if it hung.
    Hangs,
    /// Sends these bytes whatever it is told.
    Says(Vec<u8>),
    /// Sends these bytes and closes the connection.
    Leaves(Vec<u8>),
}

pub struct Discord {
    events: Receiver<Event>,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

pub fn frame(kind: u32, data: &Value) -> Vec<u8> {
    let data = data.to_string();
    let mut out = kind.to_le_bytes().to_vec();
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data.as_bytes());
    out
}

/// A place no Discord looks at or listens on.
pub fn place() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let name = format!(
        "rml-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    if cfg!(windows) {
        PathBuf::from(format!(r"\\.\pipe\{name}"))
    } else {
        std::env::temp_dir().join(name)
    }
}

impl Discord {
    pub fn open(place: &Path, manner: Manner) -> Self {
        let (sender, events) = channel();
        let (stop, stopped) = oneshot::channel();
        let (ready, listening) = channel();
        let place = place.to_path_buf();
        let thread = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(listen(&place, &manner, &sender, &ready, stopped));
            #[cfg(unix)]
            let _ = std::fs::remove_file(&place);
        });
        listening.recv().expect("the channel could not be made");
        Self {
            events,
            stop: Some(stop),
            thread: Some(thread),
        }
    }

    #[track_caller]
    pub fn next(&self) -> Event {
        loop {
            match self.events.recv_timeout(Duration::from_secs(20)) {
                Ok(Event::Got(PING, _)) => {}
                Ok(event) => return event,
                Err(e) => panic!("nothing came: {e}"),
            }
        }
    }

    /// The next activity, after a greeting if there is one.
    #[track_caller]
    pub fn activity(&self) -> Value {
        loop {
            match self.next() {
                Event::Got(FRAME, mut data) => {
                    assert_eq!(data["cmd"], "SET_ACTIVITY", "{data}");
                    return data["args"]["activity"].take();
                }
                Event::Connected | Event::Got(HANDSHAKE, _) => {}
                event => panic!("{event:?}"),
            }
        }
    }

    pub fn quiet(&self, time: Duration) -> bool {
        let until = std::time::Instant::now() + time;
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            match self.events.recv_timeout(left) {
                Ok(Event::Got(PING, _)) => {}
                Ok(_) => return false,
                Err(_) => return true,
            }
        }
    }
}

impl Drop for Discord {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(windows)]
async fn listen(
    place: &Path,
    manner: &Manner,
    events: &Sender<Event>,
    ready: &Sender<()>,
    mut stopped: oneshot::Receiver<()>,
) {
    use tokio::net::windows::named_pipe::ServerOptions;

    loop {
        let mut server = ServerOptions::new().create(place).unwrap();
        let _ = ready.send(());
        tokio::select! {
            _ = &mut stopped => {
                // A pipe dropped together with the runtime can stay open: its client would
                // wait forever
                let _ = server.disconnect();
                return;
            }
            () = async {
                if server.connect().await.is_ok() {
                    serve(&mut server, manner, events).await;
                }
            } => {}
        }
    }
}

#[cfg(unix)]
async fn listen(
    place: &Path,
    manner: &Manner,
    events: &Sender<Event>,
    ready: &Sender<()>,
    mut stopped: oneshot::Receiver<()>,
) {
    let listener = tokio::net::UnixListener::bind(place).unwrap();
    let _ = ready.send(());
    loop {
        tokio::select! {
            _ = &mut stopped => return,
            () = async {
                if let Ok((stream, _)) = listener.accept().await {
                    serve(stream, manner, events).await;
                }
            } => {}
        }
    }
}

async fn serve(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    manner: &Manner,
    events: &Sender<Event>,
) {
    let _ = events.send(Event::Connected);
    match manner {
        Manner::Hangs => std::future::pending().await,
        Manner::Says(bytes) | Manner::Leaves(bytes) => {
            let _ = stream.write_all(bytes).await;
            let _ = stream.flush().await;
            // Else the bytes could be lost with the connection
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Manner::Answers => {}
    }
    if !matches!(manner, Manner::Leaves(_)) {
        while let Some((kind, data)) = read(&mut stream).await {
            let answer = match (manner, kind) {
                (Manner::Answers, HANDSHAKE) => {
                    let ready = json!({"cmd": "DISPATCH", "evt": "READY", "data": {"v": 1}});
                    Some(frame(FRAME, &ready))
                }
                (Manner::Answers, FRAME) => Some(frame(FRAME, &data)),
                (Manner::Answers, PING) => Some(frame(PONG, &data)),
                _ => None,
            };
            let _ = events.send(Event::Got(kind, data));
            // One that has left already may still have said something
            if let Some(answer) = answer {
                let _ = stream.write_all(&answer).await;
            }
        }
    }
    let _ = events.send(Event::Closed);
}

async fn read(stream: &mut (impl AsyncRead + Unpin)) -> Option<(u32, Value)> {
    let kind = stream.read_u32_le().await.ok()?;
    let length = stream.read_u32_le().await.ok()?;
    let mut data = vec![0; length as usize];
    stream.read_exact(&mut data).await.ok()?;
    Some((kind, serde_json::from_slice(&data).unwrap()))
}
