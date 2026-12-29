//! Asking about a server and telling it what to do, from any process.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use super::control::{Access, MAX_WAIT, Op, check_command};
use super::error::ServerError;
use super::process::{Life, ProcessId};
use super::state::{
    CONTROL, HostLock, JAVA, LAST, Last, ServerState, ServerStatus, check_orphan, orphan, read_json,
};
use super::store::{Server, Servers};

const ANSWER_TIME: Duration = Duration::from_secs(5);
const MAX_ANSWER: u64 = 8 * 1024 * 1024;
/// How long Java may take to save the world when it is asked to end by a signal.
const SIGNAL_TIME: Duration = Duration::from_secs(20);
/// How long a background process may stay after its server ended.
const ENDING_TIME: Duration = Duration::from_secs(5);
const KILL_TIME: Duration = Duration::from_secs(10);

/// A connection to the background process of a server. Every call blocks for a
/// moment, and may be made from any thread.
#[derive(Clone)]
pub struct ServerClient {
    name: String,
    control: PathBuf,
    server: PathBuf,
}

/// Output of a server.
#[derive(Debug, Clone, Default, Deserialize)]
#[non_exhaustive]
pub struct ConsoleLines {
    /// As the server wrote them: remove control characters before they are shown.
    pub lines: Vec<String>,
    /// Give this to the next [`ServerClient::lines`].
    pub next: u64,
    /// How many lines were lost because they came too fast.
    pub skipped: u64,
    pub state: ServerState,
}

enum Failure {
    /// Nobody listens: it is starting or ending.
    NotThere,
    Silent,
    Refused(String),
}

fn ask(access: &Access, op: &Op, time: Duration) -> Result<Value, Failure> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, access.port));
    let mut stream =
        TcpStream::connect_timeout(&address, ANSWER_TIME).map_err(|_| Failure::NotThere)?;
    let silent = |_| Failure::Silent;
    stream.set_read_timeout(Some(time)).map_err(silent)?;
    stream.set_write_timeout(Some(time)).map_err(silent)?;
    let mut request = serde_json::to_value(op).map_err(|_| Failure::Silent)?;
    request["key"] = access.key.as_str().into();
    stream
        .write_all(format!("{request}\n").as_bytes())
        .map_err(silent)?;
    let mut answer = String::new();
    BufReader::new(stream.take(MAX_ANSWER))
        .read_line(&mut answer)
        .map_err(silent)?;
    let answer: Value = serde_json::from_str(&answer).map_err(|_| Failure::Silent)?;
    if answer["ok"] == true {
        return Ok(answer);
    }
    let error = answer["error"].as_str().unwrap_or("it was refused");
    Err(Failure::Refused(error.to_string()))
}

impl ServerClient {
    fn new(server: &Server) -> Self {
        Self {
            name: server.name.clone(),
            control: server.state_file(CONTROL),
            server: server.dir.clone(),
        }
    }

    pub(super) fn call<T: serde::de::DeserializeOwned>(
        &self,
        op: &Op,
        wait: Duration,
    ) -> Result<T, ServerError> {
        let until = Instant::now() + ANSWER_TIME;
        loop {
            let answer = match read_json::<Access>(&self.control) {
                Some(access) => ask(&access, op, ANSWER_TIME + wait),
                None => Err(Failure::NotThere),
            };
            match answer {
                Ok(answer) => {
                    return serde_json::from_value(answer)
                        .map_err(|e| ServerError::Refused(format!("an unknown answer: {e}")));
                }
                Err(Failure::Refused(reason)) => return Err(ServerError::Refused(reason)),
                Err(Failure::NotThere | Failure::Silent) => {}
            }
            if !HostLock::held(&self.server)? {
                return Err(ServerError::NotRunning(self.name.clone()));
            }
            // Asked again only if it did not get the first request, or may get it twice
            let twice = matches!(op, Op::Status | Op::Lines { .. } | Op::Stop);
            let silent = matches!(answer, Err(Failure::Silent));
            if (silent && !twice) || Instant::now() >= until {
                return Err(ServerError::NoAnswer(self.name.clone()));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn status(&self) -> Result<ServerStatus, ServerError> {
        self.call(&Op::Status, Duration::ZERO)
    }

    /// Types a command into the console. Returns where its output begins, for
    /// [`ServerClient::lines`].
    pub fn send(&self, command: &str) -> Result<u64, ServerError> {
        #[derive(Deserialize)]
        struct Sent {
            cursor: u64,
        }
        check_command(command).map_err(ServerError::Refused)?;
        let command = command.to_string();
        let sent: Sent = self.call(&Op::Send { command }, Duration::ZERO)?;
        Ok(sent.cursor)
    }

    /// Asks the server to save its world and end, without waiting for it. See
    /// [`Servers::wait_stopped`], and [`super::STOP_TIMEOUT`].
    pub fn stop(&self) -> Result<(), ServerError> {
        self.call::<Value>(&Op::Stop, Duration::ZERO).map(drop)
    }

    /// The lines after `after`, 0 for all that are kept. Without any it waits up to
    /// `wait`, at most 20 seconds, and then returns none.
    pub fn lines(&self, after: u64, wait: Duration) -> Result<ConsoleLines, ServerError> {
        let wait = wait.min(MAX_WAIT);
        let op = Op::Lines {
            after,
            wait: wait.as_millis() as u64,
        };
        self.call(&op, wait)
    }
}

impl Servers {
    /// What the server does now. Of one that is stopped, how its last run ended.
    pub fn status(&self, name: &str) -> Result<ServerStatus, ServerError> {
        let server = self.get(name)?;
        if HostLock::held(&server.dir)? {
            match ServerClient::new(&server).status() {
                // It ended meanwhile
                Err(ServerError::NotRunning(_)) => {}
                status => return status,
            }
        }
        let properties = server.properties()?;
        let choice = server.core()?;
        let last: Last = read_json(&server.state_file(LAST)).unwrap_or_default();
        let mut status = ServerStatus {
            state: last.state,
            version: server.config.version_id.clone(),
            address: properties.address().to_string(),
            port: properties.port().unwrap_or_default(),
            exit: last.exit,
            core: choice.core,
            build: server.installed_build(&choice),
            ..ServerStatus::default()
        };
        if let Some((java, _)) = orphan(&server.dir) {
            status.state = ServerState::Orphaned;
            status.pid = Some(java.pid);
        }
        Ok(status)
    }

    /// The running server `name`.
    pub fn connect(&self, name: &str) -> Result<ServerClient, ServerError> {
        let server = self.get(name)?;
        if HostLock::held(&server.dir)? {
            let client = ServerClient::new(&server);
            // One whose server has ended only gives its clients the last lines
            if client.status()?.state.is_active() {
                return Ok(client);
            }
            return Err(ServerError::NotRunning(name.to_string()));
        }
        check_orphan(name, &server.dir)?;
        Err(ServerError::NotRunning(name.to_string()))
    }

    /// Ends the server by force and waits until it is gone: what was not saved is
    /// lost. A Java that lost its background process is first asked to end where the
    /// system can do that, and never confused with another process.
    pub fn kill(&self, name: &str) -> Result<(), ServerError> {
        let server = self.get(name)?;
        let java = read_json::<ProcessId>(&server.state_file(JAVA));
        if HostLock::held(&server.dir)? {
            let asked = ServerClient::new(&server).call::<Value>(&Op::Kill, Duration::ZERO);
            match asked {
                Ok(_) | Err(ServerError::NotRunning(_)) => {}
                // It is stuck; without Java it has nothing left to do
                Err(ServerError::NoAnswer(_)) if java.is_some() => {
                    if let Some(java) = &java {
                        java.end(true).map_err(ServerError::io(&server.dir))?;
                    }
                }
                Err(e) => return Err(e),
            }
            return self.expect_stopped(name);
        }
        match check_orphan(name, &server.dir) {
            Ok(()) => return Err(ServerError::NotRunning(name.to_string())),
            Err(ServerError::Orphaned { verified: true, .. }) => {}
            Err(e) => return Err(e),
        }
        let Some(java) = java else {
            return Err(ServerError::NotRunning(name.to_string()));
        };
        java.end(false).map_err(ServerError::io(&server.dir))?;
        if !gone_within(&java, SIGNAL_TIME) {
            java.end(true).map_err(ServerError::io(&server.dir))?;
        }
        self.expect_stopped(name)
    }

    fn expect_stopped(&self, name: &str) -> Result<(), ServerError> {
        if self.wait_stopped(name, KILL_TIME)? {
            Ok(())
        } else {
            Err(ServerError::NoAnswer(name.to_string()))
        }
    }

    /// Waits until neither Java nor the background process runs; false if that takes
    /// longer than `time`.
    pub fn wait_stopped(&self, name: &str, time: Duration) -> Result<bool, ServerError> {
        let server = self.get(name)?;
        let until = Instant::now() + time;
        while HostLock::held(&server.dir)? || orphan(&server.dir).is_some() {
            if Instant::now() >= until {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(true)
    }

    /// Whether the server could be started now, for a clear answer before anything
    /// is installed. The background process checks the same.
    pub fn check_start(&self, name: &str) -> Result<(), ServerError> {
        let server = self.get(name)?;
        self.check_no_host(&server)?;
        server.check_start()
    }

    /// Refuses while a background process runs. One whose server has ended only gives
    /// its clients the last lines, and is waited for.
    pub(super) fn check_no_host(&self, server: &Server) -> Result<(), ServerError> {
        if HostLock::busy(&server.dir)? {
            return Err(ServerError::Busy(server.name.clone()));
        }
        if !HostLock::held(&server.dir)? {
            return Ok(());
        }
        let ended = match ServerClient::new(server).status() {
            Ok(status) => !status.state.is_active(),
            Err(e) => matches!(e, ServerError::NotRunning(_)),
        };
        let until = Instant::now() + ENDING_TIME;
        while HostLock::held(&server.dir)? {
            if !ended || Instant::now() >= until {
                return Err(ServerError::AlreadyRunning(server.name.clone()));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }
}

fn gone_within(java: &ProcessId, time: Duration) -> bool {
    let until = Instant::now() + time;
    while java.life() != Life::Gone {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

impl Server {
    /// All but whether a background process runs.
    pub(super) fn check_start(&self) -> Result<(), ServerError> {
        check_orphan(&self.name, &self.dir)?;
        if !self.eula_accepted()? {
            return Err(ServerError::EulaNotAccepted(self.name.clone()));
        }
        let world = self.world()?;
        if crate::extra::resman::worlds::in_use(&world) {
            return Err(ServerError::WorldInUse(world));
        }
        let properties = self.properties()?;
        let (address, port) = (properties.address(), properties.port()?);
        let unusable = |e: std::io::Error| {
            if e.kind() == std::io::ErrorKind::AddrInUse {
                return ServerError::PortInUse {
                    address: address.to_string(),
                    port,
                };
            }
            ServerError::InvalidSettings(format!("cannot listen on {address}, port {port}: {e}"))
        };
        let found = (address.property(), port)
            .to_socket_addrs()
            .map_err(unusable)?;
        // Java listens on the first one
        let first = found.into_iter().next();
        first.map_or(Ok(()), |at| {
            TcpListener::bind(at).map(drop).map_err(unusable)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::state::{STATE_DIR, write_json};
    use super::*;

    /// A client of a background process that takes one request and closes the
    /// connection, and then ends if `ends`.
    fn silent_host(ends: bool) -> (tempfile::TempDir, ServerClient, TcpListener) {
        let temp = tempfile::tempdir().unwrap();
        let lock = HostLock::try_take(temp.path()).unwrap().unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let client = ServerClient {
            name: "s".into(),
            control: temp.path().join(STATE_DIR).join(CONTROL),
            server: temp.path().to_path_buf(),
        };
        let access = Access {
            port: listener.local_addr().unwrap().port(),
            key: "key".into(),
        };
        write_json(&client.control, &access).unwrap();
        let host = listener.try_clone().unwrap();
        std::thread::spawn(move || {
            let (stream, _) = host.accept().unwrap();
            BufReader::new(stream)
                .read_line(&mut String::new())
                .unwrap();
            if ends {
                std::thread::sleep(Duration::from_millis(100));
                drop(lock);
            } else {
                std::mem::forget(lock);
            }
        });
        (temp, client, listener)
    }

    #[test]
    fn a_question_in_the_last_moment_is_asked_again() {
        let (_temp, client, listener) = silent_host(true);
        drop(listener);
        let status = client.status();
        assert!(
            matches!(status, Err(ServerError::NotRunning(_))),
            "{status:?}"
        );
    }

    #[test]
    fn a_command_is_never_typed_twice() {
        let (_temp, client, listener) = silent_host(false);
        let sent = client.send("give @a diamond");
        assert!(matches!(sent, Err(ServerError::NoAnswer(_))), "{sent:?}");
        listener.set_nonblocking(true).unwrap();
        assert!(listener.accept().is_err());
    }
}
