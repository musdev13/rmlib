use std::io::{IsTerminal, PipeReader, Write};
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;

use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Command;
use tokio::sync::{Mutex, Notify, mpsc, watch};

use crate::core::run::build_command::build;
use crate::core::run::legacy_assets::prepare_resources;
use crate::core::run::log_config::prepare_log_config;
use crate::core::run::{LaunchExtras, LaunchOptions};
use crate::core::terminal::print_output;

#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GameStream {
    Stdout,
    Stderr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GameLine {
    pub stream: GameStream,
    pub text: String,
}

/// Every method takes `&self`, so one task can read lines while another kills the game or waits.
/// Dropping the handle leaves the game running
pub struct GameHandle {
    pid: Option<u32>,
    lines: Mutex<mpsc::Receiver<GameLine>>,
    kill: Arc<Notify>,
    status: watch::Receiver<Option<Result<ExitStatus, String>>>,
}

impl GameHandle {
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// `None` once the game closed its output, right away when output is not captured
    pub async fn next_line(&self) -> Option<GameLine> {
        self.lines.lock().await.recv().await
    }

    /// Does not wait: `wait` returns once the process has exited
    pub fn kill(&self) {
        self.kill.notify_one();
    }

    pub async fn wait(&self) -> Result<ExitStatus, String> {
        let mut status = self.status.clone();
        let result = status
            .wait_for(Option::is_some)
            .await
            .map_err(|_| "game process watcher stopped".to_string())?;
        result.clone().expect("checked by wait_for")
    }

    pub fn try_wait(&self) -> Option<Result<ExitStatus, String>> {
        self.status.borrow().clone()
    }
}

/// Where the output of the game goes.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Output {
    /// To the stdout and stderr of the launcher, as it is.
    Inherited,
    /// To [`GameHandle::next_line`].
    Captured,
    /// To the stdout and stderr of the launcher, cleaned; [`GameHandle::next_line`] ends
    /// when everything is printed. The console and stdin are shared as with `Inherited`:
    /// the game gets Ctrl+C and can be answered.
    Printed,
}

/// With `capture_output`, read lines from `next_line` to keep the bounded output
/// channel drained. If it fills, reading pauses and applies backpressure to the child.
/// Needs a running tokio runtime.
pub async fn spawn_client(
    opts: &LaunchOptions,
    capture_output: bool,
) -> Result<GameHandle, String> {
    spawn_client_with(opts, &LaunchExtras::default(), capture_output).await
}

/// [`spawn_client`] with [`LaunchExtras`].
pub async fn spawn_client_with(
    opts: &LaunchOptions,
    extras: &LaunchExtras,
    capture_output: bool,
) -> Result<GameHandle, String> {
    spawn_client_to(opts, extras, output(capture_output)).await
}

fn output(capture: bool) -> Output {
    if capture {
        Output::Captured
    } else {
        Output::Inherited
    }
}

pub(super) async fn spawn_client_to(
    opts: &LaunchOptions,
    extras: &LaunchExtras,
    output: Output,
) -> Result<GameHandle, String> {
    prepare_log_config(opts).await?;
    // Prints nothing: the messages of the command builder are for `run_client`
    let built = build(opts, extras, true)?;
    built.warn();
    let argv = built.argv;
    let spawn_dir = musutils::fs::expand(opts.spawn_dir());
    #[cfg(feature = "ely")]
    let keep_alive: Option<Box<dyn Send>> = if opts.ely && opts.betafix {
        Some(Box::new(
            crate::extra::ely::start_beta_proxy(43523).ok_or_else(|| {
                "could not start Ely.by beta skin proxy on 127.0.0.1:43523 (port may be in use)"
                    .to_string()
            })?,
        ))
    } else {
        None
    };
    #[cfg(not(feature = "ely"))]
    let keep_alive: Option<Box<dyn Send>> = None;
    prepare_resources(opts).await?;
    #[cfg(feature = "ingame")]
    if let Some(client_jar) = &built.opengl_for {
        let game_dir = musutils::fs::expand(&opts.game_path);
        // The game starts all the same, and draws as it did
        if let Err(why) = crate::extra::ingame::prefer_opengl(&game_dir, client_jar) {
            eprintln!(
                "{}: OpenGL could not be chosen for the game: {why}",
                musutils::types::Status::Warn.as_colored_str()
            );
        }
    }
    let wrapped = extras.wrapper.as_ref().is_some_and(|w| !w.is_empty());
    spawn_argv_with_keepalive(&argv, &spawn_dir, &extras.env, wrapped, output, keep_alive)
}

#[cfg(test)]
pub(crate) fn spawn_argv(
    argv: &[String],
    dir: &Path,
    capture_output: bool,
) -> Result<GameHandle, String> {
    spawn_argv_with_keepalive(argv, dir, &[], false, output(capture_output), None)
}

/// A key of the launcher is not for the mods of the game.
pub(crate) fn java_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[cfg_attr(not(feature = "curseforge"), allow(unused_mut))]
    let mut command = Command::new(program);
    #[cfg(feature = "curseforge")]
    command.env_remove(crate::extra::curseforge::KEY_VARIABLE);
    command
}

fn spawn_argv_with_keepalive(
    argv: &[String],
    dir: &Path,
    env: &[(String, String)],
    wrapped: bool,
    output: Output,
    keep_alive: Option<Box<dyn Send>>,
) -> Result<GameHandle, String> {
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| "empty command".to_string())?;

    let mut command = java_command(program);
    command
        .args(args)
        .current_dir(dir)
        .envs(env.iter().map(|(name, value)| (name, value)));
    if output == Output::Captured {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Otherwise a launcher without a console, like a GUI, opens a console window for java.exe
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let printed = match output {
        Output::Printed => {
            print_pipes(&mut command).map_err(|e| format!("could not create a pipe: {e}"))?
        }
        _ => Vec::new(),
    };
    let mut child = command.spawn().map_err(|e| {
        if wrapped {
            format!("failed to execute wrapper {program:?}: {e}")
        } else {
            format!("failed to execute java process: {e}")
        }
    })?;

    let (line_tx, line_rx) = mpsc::channel(4096);
    if let Some(out) = child.stdout.take() {
        tokio::spawn(forward_lines(out, GameStream::Stdout, line_tx.clone()));
    }
    if let Some(err) = child.stderr.take() {
        tokio::spawn(forward_lines(err, GameStream::Stderr, line_tx.clone()));
    }
    // Before anything of the game is printed: the message must not follow its question
    if output == Output::Printed {
        let _ = writeln!(
            std::io::stdout(),
            "{}: instance started successfully! Press Ctrl+C to exit.",
            musutils::types::Status::Ok.as_colored_str()
        );
    }
    for (from, to) in printed {
        let open = line_tx.clone();
        // Not a task: on Windows the runtime of tokio ends only after the last read, and
        // a process left by the game can keep the pipe open
        std::thread::spawn(move || {
            print_output(from, to);
            drop(open);
        });
    }
    drop(line_tx);

    let pid = child.id();
    let kill = Arc::new(Notify::new());
    let (status_tx, status_rx) = watch::channel(None);
    let kill_requested = Arc::clone(&kill);
    tokio::spawn(async move {
        let _keep_alive = keep_alive;
        let result = tokio::select! {
            result = child.wait() => result,
            _ = kill_requested.notified() => {
                // A wrapper that does not `exec` leaves the game as its child. They are
                // looked up while the wrapper lives, and killed after it: else it
                // could end with success first
                let started = match child.id() {
                    Some(pid) if wrapped => descendants(pid),
                    _ => Vec::new(),
                };
                let _ = child.start_kill();
                kill_all(&started).await;
                child.wait().await
            }
        };
        let _ = status_tx.send(Some(
            result.map_err(|e| format!("error waiting for game process: {e}")),
        ));
    });

    Ok(GameHandle {
        pid,
        lines: Mutex::new(line_rx),
        kill,
        status: status_rx,
    })
}

/// Gives the command pipes for its output, and returns where each has to be printed.
fn print_pipes(command: &mut Command) -> std::io::Result<Vec<(PipeReader, Box<dyn Write + Send>)>> {
    let (stdout, stdout_end) = std::io::pipe()?;
    let mut pipes: Vec<(_, Box<dyn Write + Send>)> = vec![(stdout, Box::new(std::io::stdout()))];
    // On the terminal lines stay in order only if they come through one pipe
    if std::io::stdout().is_terminal() && std::io::stderr().is_terminal() {
        command.stderr(stdout_end.try_clone()?);
    } else {
        let (stderr, stderr_end) = std::io::pipe()?;
        command.stderr(stderr_end);
        pipes.push((stderr, Box::new(std::io::stderr())));
    }
    command.stdout(stdout_end);
    Ok(pipes)
}

/// The processes started by `pid`, found through `/proc`.
#[cfg(target_os = "linux")]
pub(crate) fn descendants(pid: u32) -> Vec<u32> {
    let mut parents = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let Some(child) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        // `pid (name) state ppid ...`, and the name may hold spaces and brackets
        let parent = std::fs::read_to_string(entry.path().join("stat"))
            .ok()
            .and_then(|stat| {
                let rest = &stat[stat.rfind(')')? + 1..];
                rest.split_whitespace().nth(1)?.parse::<u32>().ok()
            });
        if let Some(parent) = parent {
            parents.push((child, parent));
        }
    }
    let mut found = vec![pid];
    let mut next = 0;
    while next < found.len() {
        let parent = found[next];
        next += 1;
        found.extend(parents.iter().filter(|p| p.1 == parent).map(|p| p.0));
    }
    found.split_off(1)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn descendants(_pid: u32) -> Vec<u32> {
    Vec::new()
}

async fn kill_all(pids: &[u32]) {
    if !pids.is_empty() {
        let _ = Command::new("kill")
            .arg("-KILL")
            .args(pids.iter().map(u32::to_string))
            .stderr(Stdio::null())
            .status()
            .await;
    }
}

// Lines are split on '\n' and decoded lossily: the game may log in a non-UTF-8 code page
async fn forward_lines<R: AsyncRead + Unpin>(
    reader: R,
    stream: GameStream,
    tx: mpsc::Sender<GameLine>,
) {
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let text = String::from_utf8_lossy(&buf)
                    .trim_end_matches(['\r', '\n'])
                    .to_string();
                // Apply backpressure instead of silently dropping game output when
                // the consumer is slower than the process.
                if tx.send(GameLine { stream, text }).await.is_err() {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "curseforge")]
    #[test]
    fn the_game_does_not_get_the_key_of_the_launcher() {
        let command = java_command("java");
        let mut changed = command.as_std().get_envs();
        assert!(changed.any(|(name, value)| name == "CURSEFORGE_API_KEY" && value.is_none()));
    }

    fn shell(script: &str) -> Vec<String> {
        if cfg!(windows) {
            vec!["cmd".into(), "/C".into(), script.into()]
        } else {
            vec!["sh".into(), "-c".into(), script.into()]
        }
    }

    fn long_running() -> Vec<String> {
        if cfg!(windows) {
            vec!["ping".into(), "-n".into(), "60".into(), "127.0.0.1".into()]
        } else {
            vec!["sleep".into(), "60".into()]
        }
    }

    #[tokio::test]
    async fn captures_stdout_and_stderr_lines() {
        let dir = std::env::temp_dir();
        // No space before the redirect: cmd would echo it as part of the text
        let game = spawn_argv(&shell("echo out&& echo err>&2"), &dir, true).unwrap();
        let mut lines = Vec::new();
        while let Some(line) = game.next_line().await {
            lines.push(line);
        }
        assert!(game.wait().await.unwrap().success());
        assert!(lines.contains(&GameLine {
            stream: GameStream::Stdout,
            text: "out".into()
        }));
        assert!(lines.contains(&GameLine {
            stream: GameStream::Stderr,
            text: "err".into()
        }));
    }

    #[tokio::test]
    async fn without_capture_next_line_ends_at_once() {
        let game = spawn_argv(&shell("exit 3"), &std::env::temp_dir(), false).unwrap();
        assert_eq!(game.next_line().await, None);
        assert_eq!(game.wait().await.unwrap().code(), Some(3));
        assert_eq!(game.try_wait().unwrap().unwrap().code(), Some(3));
    }

    #[tokio::test]
    async fn kill_stops_the_process() {
        let game = spawn_argv(&long_running(), &std::env::temp_dir(), true).unwrap();
        assert!(game.pid().is_some());
        assert!(game.try_wait().is_none());
        game.kill();
        let status = tokio::time::timeout(std::time::Duration::from_secs(10), game.wait())
            .await
            .expect("killed process did not exit")
            .unwrap();
        assert!(!status.success());
    }

    #[tokio::test]
    async fn wait_from_two_tasks() {
        let game = Arc::new(spawn_argv(&shell("exit 0"), &std::env::temp_dir(), false).unwrap());
        let other = Arc::clone(&game);
        let waiter = tokio::spawn(async move { other.wait().await });
        assert!(game.wait().await.unwrap().success());
        assert!(waiter.await.unwrap().unwrap().success());
    }

    #[tokio::test]
    async fn missing_program_errors() {
        let argv = vec!["rmlib-no-such-program".to_string()];
        let err = spawn_argv(&argv, &std::env::temp_dir(), false)
            .err()
            .unwrap();
        assert!(err.contains("failed to execute java process"), "got: {err}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn variables_and_the_status_of_a_wrapped_game() {
        let env = [("RMLIB_TEST".to_string(), "a b".to_string())];
        // `sh -c 'exec "$0" "$@"'` is a wrapper that execs the rest
        let mut argv = shell("exec \"$0\" \"$@\"");
        argv.extend(shell("echo \"$RMLIB_TEST\"; exit 7"));
        let game = spawn_argv_with_keepalive(
            &argv,
            &std::env::temp_dir(),
            &env,
            true,
            Output::Captured,
            None,
        )
        .unwrap();
        assert_eq!(game.next_line().await.unwrap().text, "a b");
        assert_eq!(game.wait().await.unwrap().code(), Some(7));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn kill_reaches_the_game_behind_a_wrapper_that_stays() {
        // The wrapper starts the game as a child and waits for it
        let argv = shell("sleep 60; true");
        let game = spawn_argv_with_keepalive(
            &argv,
            &std::env::temp_dir(),
            &[],
            true,
            Output::Captured,
            None,
        )
        .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        game.kill();
        // The output closes only when the child is gone too
        let closed = tokio::time::timeout(std::time::Duration::from_secs(10), game.next_line())
            .await
            .expect("the child of the wrapper is still running");
        assert_eq!(closed, None);
        assert!(!game.wait().await.unwrap().success());
    }

    #[tokio::test]
    async fn empty_command_errors() {
        let err = spawn_argv(&[], &std::env::temp_dir(), false).err().unwrap();
        assert_eq!(err, "empty command");
    }
}
