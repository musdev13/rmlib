//! The background process of one server. It owns Java and its console, and lives
//! exactly as long as the server is meant to run.

use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::mpsc;

use super::STOP_TIMEOUT;
use super::console::Console;
use super::control::{Access, Host, Inner, Order};
use super::error::ServerError;
use super::log_line::{self, Event};
use super::process::ProcessId;
use super::restart;
use super::schedule;
use super::state::{CONTROL, HostLock, JAVA, LAST, Last, ServerState, ServerStatus, write_json};
use super::store::{Server, Servers};

const RESTARTS: usize = 3;
const RESTART_WINDOW: Duration = Duration::from_secs(600);
const RESTART_DELAY: Duration = Duration::from_secs(2);
/// What Java started can hold the output open after Java is gone.
const DRAIN_TIME: Duration = Duration::from_secs(2);
/// For clients to get the last lines.
const LAST_WORDS: Duration = Duration::from_millis(500);
/// The rest of a longer line is left out.
const MAX_LINE: usize = 16 * 1024;

/// Runs the server `name` until it ends, and answers its clients. For a process of
/// its own, made for this: it takes over `SIGTERM`, `SIGINT` and `SIGHUP`, on which
/// it stops the server properly and returns.
///
/// Everything has to be installed, see [`Servers::install`]. What goes wrong is also
/// written to [`Server::console_log`], where whoever started it can find it.
pub async fn host(servers: &Servers, name: &str) -> Result<(), ServerError> {
    let server = servers.get(name)?;
    let lock = HostLock::take(&server.dir)
        .await?
        .ok_or_else(|| ServerError::AlreadyRunning(name.to_string()))?;
    // From here on, so that none ends this process while Java runs
    let signals = Signals::new().map_err(ServerError::io(&server.dir))?;
    super::content::recover(&server.dir)?;
    // Left by a killed process
    let control = server.state_file(CONTROL);
    let _ = std::fs::remove_file(&control);

    let log = server.console_log();
    let console = Console::open(&server.dir).map_err(ServerError::io(&log))?;
    let (orders, queue) = mpsc::channel(8);
    // A running server keeps the world it was started with
    let world = (server.worlds(), server.world_name()?);
    // `flush` is in 1.7.2 and newer
    let flush = server
        .installed_release_time()
        .is_none_or(|time| time.as_str() >= "2013-10-25");
    let host = Host::new(ServerStatus::default(), console, orders, world, flush);
    let host = Arc::new(host.map_err(ServerError::io(&control))?);
    let result = async {
        // Checked before anything is touched: a Java without its host is not forgotten
        server.check_start()?;
        // What is found if this process is killed
        save_last(
            &server,
            ServerState::Crashed,
            Some("the background process ended without stopping the server".into()),
        )?;
        let run = Run {
            server: &server,
            host: Arc::clone(&host),
            queue,
            signals,
        };
        run.all(&control).await
    }
    .await;
    if let Err(error) = &result {
        host.update(|inner| {
            inner.console.push(format!("[rml] {error}"));
            inner.status.state = ServerState::Crashed;
        });
        if !matches!(error, ServerError::Orphaned { .. }) {
            let _ = save_last(&server, ServerState::Crashed, Some(error.to_string()));
        }
    }
    let _ = std::fs::remove_file(&control);
    drop(lock);
    result
}

fn save_last(server: &Server, state: ServerState, exit: Option<String>) -> Result<(), ServerError> {
    let path = server.state_file(LAST);
    write_json(&path, &Last { state, exit }).map_err(ServerError::io(&path))
}

struct Run<'a> {
    server: &'a Server,
    host: Arc<Host>,
    queue: mpsc::Receiver<Order>,
    signals: Signals,
}

/// How one Java ended.
struct End {
    crashed: bool,
    /// The background process was told to end.
    signalled: bool,
    text: String,
}

impl Run<'_> {
    async fn all(mut self, control: &Path) -> Result<(), ServerError> {
        let properties = self.server.properties()?;
        let version = self.server.config.version_id.clone();
        let choice = self.server.core()?;
        let build = self.server.installed_build(&choice);
        let (address, port) = (properties.address().to_string(), properties.port()?);
        self.host.update(|inner| {
            inner.status.state = ServerState::Starting;
            inner.status.version = version;
            inner.status.core = choice.core;
            inner.status.build = build;
            inner.status.address = address;
            inner.status.port = port;
        });
        // Before clients can come: whoever asks finds a server that was started
        let mut java = Java::start(self.server, &self.host)?;

        let listening = async {
            let listener =
                tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
            let access = Access {
                port: listener.local_addr()?.port(),
                key: self.host.key().to_string(),
            };
            write_json(control, &access)?;
            Ok(listener)
        }
        .await;
        let listener = match listening {
            Ok(listener) => listener,
            Err(e) => {
                // Nobody could ever reach it
                let _ = java.child.kill().await;
                java.forget(self.server);
                return Err(ServerError::io(control)(e));
            }
        };
        let listening = tokio::spawn(Arc::clone(&self.host).listen(listener));
        let scheduled = tokio::spawn(schedule::run(
            Arc::clone(&self.host),
            self.server.clone(),
            schedule::HOUR,
            schedule::TICK,
        ));

        let mut crashes: Vec<Instant> = Vec::new();
        let end = loop {
            let end = self.one(java).await;
            let now = Instant::now();
            crashes.retain(|at| now.duration_since(*at) < RESTART_WINDOW);
            let again = end.crashed && !end.signalled && self.server.config.auto_restart;
            if !again {
                break end;
            }
            if crashes.len() >= RESTARTS {
                self.say(format!(
                    "crashed {} times within {} minutes, not started again",
                    crashes.len() + 1,
                    RESTART_WINDOW.as_secs() / 60
                ));
                break end;
            }
            crashes.push(now);
            self.say(format!(
                "the server crashed ({}), starting it again",
                end.text
            ));
            self.host
                .update(|inner| inner.status.state = ServerState::Starting);
            if self.told_to_stop_within(RESTART_DELAY).await {
                break End {
                    crashed: false,
                    ..end
                };
            }
            self.host.update(|inner| inner.status.restarts += 1);
            java = Java::start(self.server, &self.host)?;
        };

        let state = if end.crashed {
            ServerState::Crashed
        } else {
            ServerState::Stopped
        };
        self.say(format!("the server ended: {}", end.text));
        save_last(self.server, state, Some(end.text.clone()))?;
        self.host.update(|inner| {
            inner.status.state = state;
            inner.status.exit = Some(end.text);
        });
        // A backup that is being made is finished or given up first
        let _done = self.host.pause.lock().await;
        scheduled.abort();
        tokio::time::sleep(LAST_WORDS).await;
        listening.abort();
        Ok(())
    }

    fn say(&self, text: String) {
        self.host
            .update(|inner| inner.console.push(format!("[rml] {text}")));
    }

    async fn told_to_stop_within(&mut self, time: Duration) -> bool {
        tokio::select! {
            _ = tokio::time::sleep(time) => false,
            Some(_) = self.queue.recv() => true,
            _ = self.signals.recv() => true,
        }
    }

    /// Runs one Java to its end.
    async fn one(&mut self, mut java: Java) -> End {
        let (mut stopping, mut signalled, mut killed) = (false, false, false);
        let (mut ready, mut trouble) = (false, false);
        let mut logins = false;
        let mut status: Option<std::io::Result<ExitStatus>> = None;
        // When to end Java by force
        let mut limit = None;
        let far = Duration::from_secs(86_400);
        let mut drain = None;
        while status.is_none() || !java.lines.is_closed() || !java.lines.is_empty() {
            let left = |at: Option<Instant>| {
                at.map_or(far, |at: Instant| {
                    at.saturating_duration_since(Instant::now())
                })
            };
            let mut stop = false;
            tokio::select! {
                Some(line) = java.lines.recv() => {
                    let event = log_line::event(&line);
                    ready |= event == Some(Event::Ready);
                    if event == Some(Event::Ready) {
                        restart::ready(self.server);
                    }
                    trouble |= event == Some(Event::Crashed);
                    self.host.update(|inner| {
                        inner.console.push(line);
                        note(inner, event, &mut logins);
                    });
                }
                ended = java.child.wait(), if status.is_none() => {
                    status = Some(ended);
                    drain = Some(Instant::now() + DRAIN_TIME);
                    self.host.update(|inner| inner.input = None);
                }
                Some(order) = self.queue.recv() => match order {
                    Order::Stop => stop = true,
                    Order::Kill => {
                        killed = true;
                        let _ = java.child.start_kill();
                    }
                },
                _ = self.signals.recv() => {
                    stop = true;
                    signalled = true;
                    limit = limit.or(Some(Instant::now() + STOP_TIMEOUT));
                }
                _ = tokio::time::sleep(left(limit)), if limit.is_some() && status.is_none() => {
                    killed = true;
                    limit = None;
                    self.say("the server did not stop in time and is ended by force".into());
                    let _ = java.child.start_kill();
                }
                _ = tokio::time::sleep(left(drain)), if drain.is_some() => break,
            }
            if stop && status.is_none() {
                stopping = true;
                self.host.update(|inner| {
                    inner.status.state = ServerState::Stopping;
                    // Full: it reads nothing, and only force is left
                    if let Some(input) = &inner.input {
                        let _ = input.try_send("stop".into());
                    }
                });
            }
        }
        java.forget(self.server);
        self.host.update(|inner| {
            inner.input = None;
            inner.status.players.clear();
            inner.status.pid = None;
            inner.status.started = None;
        });
        let (success, text) = match status {
            Some(Ok(status)) => (status.success(), status.to_string()),
            Some(Err(e)) => (false, e.to_string()),
            None => (false, "unknown".into()),
        };
        // A server that fails often still exits with 0
        let failed = !success || trouble || !ready;
        End {
            crashed: failed && !stopping && !killed,
            signalled,
            text: if killed {
                format!("by force, {text}")
            } else {
                text
            },
        }
    }
}

fn note(inner: &mut Inner, event: Option<Event>, logins: &mut bool) {
    let status = &mut inner.status;
    let mut join = |name: String| {
        if !status.players.contains(&name) {
            status.players.push(name);
        }
    };
    match event {
        Some(Event::Ready) if status.state == ServerState::Starting => {
            status.state = ServerState::Running;
        }
        Some(Event::Stopping) => status.state = ServerState::Stopping,
        Some(Event::LoggedIn(name)) => {
            *logins = true;
            join(name);
        }
        // The name shown may differ from that of the account
        Some(Event::Joined(name)) if !*logins => join(name),
        Some(Event::Left(name)) => status.players.retain(|player| *player != name),
        _ => {}
    }
}

struct Java {
    child: Child,
    lines: mpsc::Receiver<String>,
}

impl Java {
    fn start(server: &Server, host: &Host) -> Result<Self, ServerError> {
        let (java, args) = server.command()?;
        let mut command = crate::core::run::java_command(&java);
        command
            .args(&args)
            .current_dir(&server.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // The background process has no console, so Java would open one
        #[cfg(windows)]
        command.creation_flags(crate::core::run::CREATE_NO_WINDOW);
        let mut child = command
            .spawn()
            .map_err(|e| ServerError::Java(format!("cannot start {}: {e}", java.display())))?;
        let pid = child.id().unwrap_or_default();
        let record = server.state_file(JAVA);
        let saved = write_json(&record, &ProcessId::of(pid));
        restart::record(server, pid);

        let (tx, lines) = mpsc::channel(1024);
        if let Some(out) = child.stdout.take() {
            tokio::spawn(read_lines(out, tx.clone()));
        }
        if let Some(err) = child.stderr.take() {
            tokio::spawn(read_lines(err, tx));
        }
        let (input, commands) = mpsc::channel(256);
        if let Some(stdin) = child.stdin.take() {
            tokio::spawn(type_commands(stdin, commands));
        }
        if let Err(e) = saved {
            // Could not be found again if this process is killed
            let _ = child.start_kill();
            return Err(ServerError::io(&record)(e));
        }
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_secs());
        host.update(|inner| {
            inner.input = Some(input);
            inner.status.pid = Some(pid);
            inner.status.started = Some(started);
        });
        Ok(Self { child, lines })
    }

    fn forget(&self, server: &Server) {
        let _ = std::fs::remove_file(server.state_file(JAVA));
    }
}

/// A task of its own: a server that reads nothing blocks only this.
async fn type_commands(mut stdin: ChildStdin, mut commands: mpsc::Receiver<String>) {
    while let Some(command) = commands.recv().await {
        let line = format!("{command}\n");
        if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            break;
        }
    }
}

async fn read_lines(reader: impl AsyncRead + Unpin, lines: mpsc::Sender<String>) {
    let mut reader = BufReader::new(reader);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        let mut limited = (&mut reader).take(MAX_LINE as u64);
        if !matches!(limited.read_until(b'\n', &mut buffer).await, Ok(1..)) {
            break;
        }
        let mut text = String::from_utf8_lossy(&buffer)
            .trim_end_matches(['\r', '\n'])
            .to_string();
        if buffer.len() == MAX_LINE && buffer.last() != Some(&b'\n') {
            // Not as a line of its own: it could pass for one of the server
            text.push('…');
            if skip_line(&mut reader).await.is_err() {
                break;
            }
        }
        if lines.send(text).await.is_err() {
            break;
        }
    }
}

async fn skip_line(reader: &mut (impl AsyncBufReadExt + Unpin)) -> std::io::Result<()> {
    loop {
        let part = reader.fill_buf().await?;
        let end = part.iter().position(|b| *b == b'\n');
        let used = end.map_or(part.len(), |at| at + 1);
        reader.consume(used);
        if end.is_some() || used == 0 {
            return Ok(());
        }
    }
}

#[cfg(unix)]
struct Signals([tokio::signal::unix::Signal; 3]);

#[cfg(unix)]
impl Signals {
    fn new() -> std::io::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(Self([
            signal(SignalKind::terminate())?,
            signal(SignalKind::interrupt())?,
            signal(SignalKind::hangup())?,
        ]))
    }

    async fn recv(&mut self) {
        let [terminate, interrupt, hangup] = &mut self.0;
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
            _ = hangup.recv() => {}
        }
    }
}

/// A background process without a console gets none.
#[cfg(not(unix))]
struct Signals;

#[cfg(not(unix))]
impl Signals {
    fn new() -> std::io::Result<Self> {
        Ok(Self)
    }

    async fn recv(&mut self) {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_rest_of_a_long_line_is_no_line() {
        let forged = "[12:00:00] [Server thread/INFO]: Alex joined the game";
        let text = format!("{}{forged}\r\nnext\n\nlast", "x".repeat(MAX_LINE));
        let (tx, mut lines) = mpsc::channel(10);
        read_lines(text.as_bytes(), tx).await;
        assert_eq!(lines.recv().await.unwrap().len(), MAX_LINE + '…'.len_utf8());
        for line in ["next", "", "last"] {
            assert_eq!(lines.recv().await.unwrap(), line);
        }
        assert_eq!(lines.recv().await, None);
    }
}
