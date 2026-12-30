//! Servers with a stand-in for Java. This executable plays three parts, so that the
//! tests work on every system: the tests, the background process (`host ROOT NAME`)
//! and Java (`… -jar server.jar nogui`). That is why it has a `main` of its own.

mod common;
#[path = "common/http.rs"]
mod http;

use std::io::{BufRead, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, Instant};

use common::TempDir;
use rmlib::core::icons;
use rmlib::extra::instances::crash::CrashCause;
use rmlib::extra::instances::{CleanCategory, CleanDirs, CleanOptions, Instances, plan_cleanup};
use rmlib::extra::server::{
    Address, PendingRestart, PlayerAction, PlayerDone, PlayerList, Properties, Server,
    ServerConfig, ServerCore, ServerError, ServerEvent, ServerIcon, ServerState, Servers, host,
};

const TESTS: &[(&str, fn())] = &[
    ("a_pending_restart_is_told", a_pending_restart_is_told),
    (
        "lan_addresses_follow_server_ip",
        lan_addresses_follow_server_ip,
    ),
    ("a_crash_is_explained", a_crash_is_explained),
    ("starts_answers_and_stops", starts_answers_and_stops),
    ("several_clients_at_once", several_clients_at_once),
    ("strangers_are_refused", strangers_are_refused),
    ("chat_does_not_forge_players", chat_does_not_forge_players),
    ("a_crash_is_told_from_a_stop", a_crash_is_told_from_a_stop),
    ("restarts_are_limited", restarts_are_limited),
    ("a_restart_can_be_called_off", a_restart_can_be_called_off),
    ("only_one_runs", only_one_runs),
    ("a_java_without_host_is_found", a_java_without_host_is_found),
    ("a_deaf_server_can_be_killed", a_deaf_server_can_be_killed),
    ("what_prevents_a_start", what_prevents_a_start),
    ("files_are_installed_once", files_are_installed_once),
    (
        "a_running_server_is_backed_up_and_restored",
        a_running_server_is_backed_up_and_restored,
    ),
    (
        "saving_is_turned_on_again_whatever_happens",
        saving_is_turned_on_again_whatever_happens,
    ),
    (
        "a_save_typed_before_is_not_that_of_the_backup",
        a_save_typed_before_is_not_that_of_the_backup,
    ),
    (
        "servers_made_from_bukkit_have_folders_beside_the_world",
        servers_made_from_bukkit_have_folders_beside_the_world,
    ),
    ("players_are_managed", players_are_managed),
    (
        "a_version_change_keeps_or_replaces_all",
        a_version_change_keeps_or_replaces_all,
    ),
    (
        "data_packs_are_added_and_removed",
        data_packs_are_added_and_removed,
    ),
    (
        "clean_keeps_the_java_of_servers",
        clean_keeps_the_java_of_servers,
    ),
    (
        "icons_leave_the_users_picture_alone",
        icons_leave_the_users_picture_alone,
    ),
    #[cfg(unix)]
    ("signals_stop_the_server", signals_stop_the_server),
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "-jar") {
        return java(&args);
    }
    if let [part, root, name] = &args[..]
        && part == "host"
    {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        if let Err(e) = runtime.block_on(host(&Servers::at(root), name)) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    // As the usual test runner, as far as it is needed here
    let filters: Vec<&String> = args.iter().filter(|arg| !arg.starts_with('-')).collect();
    let chosen = TESTS
        .iter()
        .filter(|(name, _)| filters.is_empty() || filters.iter().any(|f| name.contains(*f)));
    if args.iter().any(|arg| arg == "--list") {
        for (name, _) in chosen {
            println!("{name}: test");
        }
        return;
    }
    // No test and no child sees the real home
    let home = TempDir::new("server_home");
    for (name, value) in [
        ("HOME", home.path().to_path_buf()),
        ("USERPROFILE", home.path().to_path_buf()),
        ("XDG_CONFIG_HOME", home.join("config")),
        ("APPDATA", home.join("config")),
    ] {
        // SAFETY: there are no other threads yet
        unsafe { std::env::set_var(name, value) };
    }
    let running: Vec<_> = chosen
        .map(|(name, test)| (name, std::thread::spawn(test)))
        .collect();
    let mut failed = 0;
    for (name, test) in running {
        let ok = test.join().is_ok();
        failed += usize::from(!ok);
        println!("test {name} ... {}", if ok { "ok" } else { "FAILED" });
    }
    drop(home);
    println!("\ntest result: {failed} failed");
    std::process::exit(i32::from(failed > 0));
}

/// The stand-in. `mode` in the directory of the server changes what it does. It ends
/// when its directory is removed, so that no failed test leaves it behind.
fn java(args: &[String]) {
    let say = |text: &str| println!("[12:00:00] [Server thread/INFO]: {text}");
    let mode = std::fs::read_to_string("mode").unwrap_or_default();
    let mut starts = std::fs::File::options()
        .create(true)
        .append(true)
        .open("starts")
        .unwrap();
    writeln!(starts, "{}", args.join(" ")).unwrap();
    say("Starting minecraft server");
    if mode == "crash" {
        std::process::exit(1);
    }
    std::fs::create_dir_all("world").unwrap();
    #[cfg(unix)]
    let _lock = lock_world();
    if mode != "slow" {
        say("Done (0.1s)! For help, type \"help\"");
    }
    let (tx, lines) = std::sync::mpsc::channel();
    let deaf = mode == "deaf";
    std::thread::spawn(move || {
        if deaf {
            loop {
                std::thread::park();
            }
        }
        for line in std::io::stdin().lock().lines() {
            if line.is_err() || tx.send(line.unwrap()).is_err() {
                return;
            }
        }
    });
    let start = Instant::now();
    while Path::new("rml-server.json").exists() && start.elapsed() < Duration::from_secs(120) {
        // Java goes on without its input
        let line = lines.recv_timeout(Duration::from_millis(50));
        let line = line.unwrap_or_default();
        if line.is_empty() {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        let mut commands = std::fs::File::options()
            .create(true)
            .append(true)
            .open("commands")
            .unwrap();
        writeln!(commands, "{line}").unwrap();
        // How it saves is read at each command
        let mode = std::fs::read_to_string("mode").unwrap_or_default();
        match line.split_once(' ').unwrap_or((&line, "")) {
            ("save-off", _) if mode == "was_off" => say("Saving is already turned off"),
            ("save-off", _) => say("Automatic saving is now disabled"),
            ("save-on", _) => say("Automatic saving is now enabled"),
            ("save-all", _) if mode == "never_saves" => {}
            ("save-all", _) => {
                if mode == "saves_slowly" {
                    std::thread::sleep(Duration::from_millis(700));
                }
                say("Saved the game");
            }
            ("stop", _) => {
                say("Stopping the server");
                std::fs::write("world/level.dat", "saved").unwrap();
                return;
            }
            ("crash", _) => {
                say("Encountered an unexpected exception");
                return;
            }
            ("exit", code) => std::process::exit(code.parse().unwrap()),
            ("log", text) => say(text),
            (command, _) => say(&format!("Unknown command: {command}")),
        }
    }
}

/// As Java does it.
#[cfg(unix)]
fn lock_world() -> std::fs::File {
    use std::os::fd::AsRawFd;
    let file = std::fs::File::create("world/session.lock").unwrap();
    // SAFETY: `flock` is plain data; the descriptor is open and `lock` outlives the call
    unsafe {
        let mut lock: libc::flock = std::mem::zeroed();
        lock.l_type = libc::F_WRLCK as _;
        assert_eq!(libc::fcntl(file.as_raw_fd(), libc::F_SETLK, &lock), 0);
    }
    file
}

/// One server in its own directory.
struct Home {
    tmp: TempDir,
    servers: Servers,
    hosts: Vec<Child>,
}

const NAME: &str = "my";

impl Home {
    /// With a version of its own, whose files come from here.
    fn new(test: &str) -> Self {
        let tmp = TempDir::new(test);
        let servers = Servers::at(tmp.join("servers"));
        let version = format!("test-{test}");
        let jar = b"abc";
        let web = http::Server::start(move |_, stream| http::ok(stream, jar));
        write_version(&version, &web, Some(3));

        let mut config = ServerConfig::new(version);
        config.java = Some(std::env::current_exe().unwrap());
        let mut properties = Properties::new_server();
        properties.set("server-port", &free_port().to_string());
        let server = servers.create(NAME, &config, &properties).unwrap();
        server.accept_eula().unwrap();
        block_on(servers.install(NAME, |_| {})).unwrap();
        Self {
            tmp,
            servers,
            hosts: Vec::new(),
        }
    }

    fn server(&self) -> Server {
        self.servers.get(NAME).unwrap()
    }

    fn path(&self, path: &str) -> PathBuf {
        self.server().dir.join(path)
    }

    fn mode(&self, mode: &str) {
        std::fs::write(self.path("mode"), mode).unwrap();
    }

    fn spawn(&mut self) {
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "host".as_ref(),
                self.tmp.join("servers").as_os_str(),
                NAME.as_ref(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn();
        self.hosts.push(child.unwrap());
    }

    fn state(&self) -> ServerState {
        self.servers.status(NAME).unwrap().state
    }

    fn start(&mut self) {
        self.spawn();
        self.wait_for(ServerState::Running);
    }

    fn wait_for(&self, state: ServerState) {
        until(&format!("no {state}"), || self.state() == state);
    }

    /// The last background process ended, with this success.
    fn ended(&mut self, success: bool) {
        let host = self.hosts.last_mut().unwrap();
        let mut status = None;
        until("the host still runs", || {
            status = host.try_wait().unwrap();
            status.is_some()
        });
        assert_eq!(status.unwrap().success(), success);
    }

    fn send(&self, command: &str) -> Result<u64, ServerError> {
        self.servers.connect(NAME)?.send(command)
    }

    fn starts(&self) -> usize {
        let starts = std::fs::read_to_string(self.path("starts")).unwrap_or_default();
        starts.lines().count()
    }

    fn access(&self) -> (u16, String) {
        let access = std::fs::read(self.path("rml-host/control.json")).unwrap();
        let access: serde_json::Value = serde_json::from_slice(&access).unwrap();
        let port = access["port"].as_u64().unwrap() as u16;
        (port, access["key"].as_str().unwrap().to_string())
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        for host in &mut self.hosts {
            let _ = host.kill();
            let _ = host.wait();
        }
        // What was left alone ends by itself once the directory is gone
        let _ = self.servers.kill(NAME);
    }
}

fn block_on<T>(work: impl Future<Output = T>) -> T {
    tokio::runtime::Runtime::new().unwrap().block_on(work)
}

fn write_version(id: &str, web: &http::Server, size: Option<u64>) {
    write_version_of(id, web, size, "2024-01-01T00:00:00+00:00");
}

fn write_version_of(id: &str, web: &http::Server, size: Option<u64>, time: &str) {
    let mut json = serde_json::json!({
        "id": id,
        "releaseTime": time,
        "javaVersion": {"component": "java-runtime-test", "majorVersion": 99},
        "downloads": {},
    });
    if let Some(size) = size {
        json["downloads"]["server"] = serde_json::json!({
            "url": web.url("/server.jar"),
            "sha1": "a9993e364706816aba3e25717850c26c9cd0d89d",
            "size": size,
        });
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let path = home.join(format!("rml/versions/{id}/{id}.json"));
    common::write_file(&path, json.to_string().as_bytes());
}

/// A free port below those that systems give out by themselves (from 32768 on):
/// another test may get such a one at any time.
fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let first = std::process::id() as u16 % 10_000;
    loop {
        let port = 20_000 + (first + NEXT.fetch_add(1, Ordering::Relaxed)) % 10_000;
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(30), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn starts_answers_and_stops() {
    let mut home = Home::new("start");
    let mut server = home.server();
    server.config.ram = Some("1".into());
    server.config.jvm_args = Some("-Da=\"b c\"".into());
    home.servers.save(&server).unwrap();
    let stopped = home.servers.status(NAME).unwrap();
    assert_eq!(stopped.state, ServerState::Stopped);
    assert_eq!(stopped.address, "localhost");
    assert!(matches!(
        home.servers.connect(NAME),
        Err(ServerError::NotRunning(_))
    ));

    home.start();
    let status = home.servers.status(NAME).unwrap();
    assert!(status.pid.is_some() && status.started.is_some());
    assert_eq!(status.version, "test-start");
    assert_eq!(status.port, server.properties().unwrap().port().unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = std::fs::metadata(home.path("rml-host/control.json")).unwrap();
        assert_eq!(file.permissions().mode() & 0o777, 0o600);
    }

    // What a command answers comes after its cursor, and a wait ends with it
    let client = home.servers.connect(NAME).unwrap();
    let cursor = client.send("log привет").unwrap();
    let lines = client.lines(cursor, Duration::from_secs(10)).unwrap();
    assert_eq!(lines.lines[0], "> log привет");
    until("no answer", || {
        let lines = client.lines(cursor, Duration::from_secs(10)).unwrap();
        lines.lines.last().unwrap().ends_with("]: привет")
    });
    for bad in ["", "say a\nstop", "a\r", "\u{1b}[2J"] {
        assert!(matches!(client.send(bad), Err(ServerError::Refused(_))));
    }

    client.stop().unwrap();
    home.ended(true);
    let status = home.servers.status(NAME).unwrap();
    assert_eq!((status.state, status.pid), (ServerState::Stopped, None));
    assert_eq!(
        std::fs::read_to_string(home.path("world/level.dat")).unwrap(),
        "saved"
    );
    assert!(!home.path("rml-host/control.json").exists());
    assert!(!home.path("rml-host/java.json").exists());
    let started = std::fs::read_to_string(home.path("starts")).unwrap();
    assert_eq!(
        started,
        "-Xmx1G -Dlog4j2.formatMsgNoLookups=true -Dfile.encoding=UTF-8 -Dstdin.encoding=UTF-8 \
         -Dstdout.encoding=UTF-8 -Dstderr.encoding=UTF-8 -Da=b c -jar server.jar nogui\n"
    );
    let log = std::fs::read_to_string(home.server().console_log()).unwrap();
    assert!(log.contains("Done (") && log.contains("Stopping the server"));

    // And again, with `stop` typed as a command
    home.start();
    home.send("stop").unwrap();
    home.ended(true);
    assert_eq!(home.state(), ServerState::Stopped);
}

fn several_clients_at_once() {
    let mut home = Home::new("clients");
    home.start();
    let client = home.servers.connect(NAME).unwrap();
    std::thread::scope(|scope| {
        for n in 0..4 {
            let client = client.clone();
            scope.spawn(move || {
                let text = format!("from {n}");
                let mut cursor = client.send(&format!("log {text}")).unwrap();
                let start = Instant::now();
                loop {
                    let lines = client.lines(cursor, Duration::from_secs(5)).unwrap();
                    if lines
                        .lines
                        .iter()
                        .any(|l| l.ends_with(&format!("]: {text}")))
                    {
                        break;
                    }
                    cursor = lines.next;
                    assert!(start.elapsed() < Duration::from_secs(20));
                }
            });
        }
    });
    client.stop().unwrap();
    home.ended(true);
}

fn request(port: u16, request: &str) -> serde_json::Value {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(format!("{request}\n").as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    serde_json::from_str(&answer).unwrap()
}

fn strangers_are_refused() {
    let mut home = Home::new("strangers");
    home.start();
    let (port, key) = home.access();
    let mut other = key.clone();
    let last = if other.pop() == Some('0') { '1' } else { '0' };
    other.push(last);
    for wrong in [
        r#"{"op":"kill"}"#.to_string(),
        r#"{"op":"kill","key":""}"#.into(),
        r#"{"op":"kill","key":7}"#.into(),
        format!(r#"{{"op":"kill","key":"{other}"}}"#),
        format!(r#"{{"op":"kill","key":"{}"}}"#, &key[1..]),
        "[]".into(),
        "kill".into(),
    ] {
        let answer = request(port, &wrong);
        assert_eq!(answer["ok"], false, "{wrong}");
        assert!(!answer.to_string().contains(&key[1..]));
    }
    let unknown = request(port, &format!(r#"{{"op":"dance","key":"{key}"}}"#));
    assert_eq!(unknown["ok"], false);
    let forged = serde_json::json!({"op": "send", "key": key, "command": "log a\nstop"});
    assert_eq!(request(port, &forged.to_string())["ok"], false);

    // Neither one that says nothing nor one that says too much is in the way
    let mut silent: Vec<TcpStream> = (0..40)
        .map(|_| TcpStream::connect(("127.0.0.1", port)).unwrap())
        .collect();
    silent[0].write_all(b"{\"op\":").unwrap();
    let _ = silent[1].write_all(&vec![b'x'; 100_000]);
    let start = Instant::now();
    assert_eq!(home.state(), ServerState::Running);
    assert!(start.elapsed() < Duration::from_secs(3));
    let mut end = [0];
    silent[2]
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    assert_eq!(silent[2].read(&mut end).unwrap(), 0, "still connected");
    drop(silent);
    home.servers.kill(NAME).unwrap();
    home.ended(true);
    assert_eq!(home.state(), ServerState::Stopped);
}

fn chat_does_not_forge_players() {
    let mut home = Home::new("chat");
    home.start();
    let players = |home: &Home| home.servers.status(NAME).unwrap().players;
    home.send("log Steve joined the game").unwrap();
    until("no Steve", || players(&home) == ["Steve"]);
    home.send("log <Steve> Alex joined the game").unwrap();
    home.send("log * Steve Alex joined the game").unwrap();
    home.send("log <Steve> Steve left the game").unwrap();
    home.send("log <Steve> Stopping the server").unwrap();
    home.send("log Kai[/127.0.0.1:5] logged in with entity id 3 at (0, 0, 0)")
        .unwrap();
    until("no Kai", || players(&home) == ["Steve", "Kai"]);
    // The decorated name of the same player
    home.send("log VIP-Kai joined the game").unwrap();
    home.send("log Steve lost connection: Disconnected")
        .unwrap();
    until("Steve is still there", || players(&home) == ["Kai"]);
    assert_eq!(home.state(), ServerState::Running);
    home.servers.connect(NAME).unwrap().stop().unwrap();
    home.ended(true);
    assert!(players(&home).is_empty());
}

fn a_crash_is_told_from_a_stop() {
    let mut home = Home::new("crash");
    // As Minecraft: a report, and yet an exit with success
    for (command, state) in [
        ("crash", ServerState::Crashed),
        ("exit 3", ServerState::Crashed),
        ("exit 0", ServerState::Stopped),
    ] {
        home.start();
        home.send(command).unwrap();
        home.ended(true);
        let status = home.servers.status(NAME).unwrap();
        assert_eq!(status.state, state, "{command}");
        assert_eq!(status.restarts, 0);
        assert!(status.exit.is_some());
    }
    home.mode("crash");
    home.spawn();
    home.ended(true);
    let status = home.servers.status(NAME).unwrap();
    assert_eq!(status.state, ServerState::Crashed);
    assert!(status.exit.unwrap().contains('1'));
}

fn with_restarts(test: &str, mode: &str) -> Home {
    let home = Home::new(test);
    let mut server = home.server();
    server.config.auto_restart = true;
    home.servers.save(&server).unwrap();
    home.mode(mode);
    home
}

fn restarts_are_limited() {
    let mut home = with_restarts("restarts", "crash");
    home.spawn();
    home.ended(true);
    assert_eq!(home.state(), ServerState::Crashed);
    assert_eq!(home.starts(), 4);
    let log = std::fs::read_to_string(home.server().console_log()).unwrap();
    assert!(log.contains("crashed 4 times within 10 minutes"), "{log}");
}

fn a_restart_can_be_called_off() {
    let mut home = with_restarts("called_off", "");
    home.start();
    home.send("exit 1").unwrap();
    until("not started again", || home.starts() == 2);
    home.wait_for(ServerState::Running);
    assert_eq!(home.servers.status(NAME).unwrap().restarts, 1);
    // Never after a requested stop, however the server ends
    home.servers.connect(NAME).unwrap().stop().unwrap();
    home.ended(true);
    assert_eq!(home.starts(), 2);
    assert_eq!(home.state(), ServerState::Stopped);

    home.start();
    home.send("exit 1").unwrap();
    home.wait_for(ServerState::Starting);
    home.servers.connect(NAME).unwrap().stop().unwrap();
    home.ended(true);
    assert_eq!(home.starts(), 3);
    assert_eq!(home.state(), ServerState::Stopped);
}

fn only_one_runs() {
    let mut home = Home::new("one");
    home.start();
    assert!(matches!(
        home.servers.check_start(NAME),
        Err(ServerError::AlreadyRunning(_))
    ));
    assert!(matches!(
        home.servers.delete(NAME),
        Err(ServerError::AlreadyRunning(_))
    ));
    home.spawn();
    home.ended(false);
    assert_eq!(home.state(), ServerState::Running);
    assert_eq!(home.starts(), 1);
    // Its log was left alone
    let log = std::fs::read_to_string(home.server().console_log()).unwrap();
    assert!(log.contains("Done ("));
    home.servers.connect(NAME).unwrap().stop().unwrap();
    until("still runs", || home.state() == ServerState::Stopped);
    home.servers.delete(NAME).unwrap();
    assert!(home.servers.names().unwrap().is_empty());
}

fn a_java_without_host_is_found() {
    let mut home = Home::new("orphan");
    home.start();
    let pid = home.servers.status(NAME).unwrap().pid;
    let host = home.hosts.last_mut().unwrap();
    host.kill().unwrap();
    host.wait().unwrap();

    let status = home.servers.status(NAME).unwrap();
    assert_eq!((status.state, status.pid), (ServerState::Orphaned, pid));
    let orphaned = |result: Result<(), ServerError>| {
        matches!(result, Err(ServerError::Orphaned { verified: true, .. }))
    };
    assert!(orphaned(home.servers.check_start(NAME)));
    assert!(orphaned(home.servers.connect(NAME).map(drop)));
    assert!(orphaned(home.servers.delete(NAME)));
    home.spawn();
    home.ended(false);
    assert_eq!(home.starts(), 1);
    assert_eq!(home.state(), ServerState::Orphaned);

    let record = home.path("rml-host/java.json");
    let java = std::fs::read(&record).unwrap();
    // Without the record the lock of the world still tells
    #[cfg(unix)]
    {
        std::fs::remove_file(&record).unwrap();
        assert!(matches!(
            home.servers.check_start(NAME),
            Err(ServerError::WorldInUse(_))
        ));
    }

    // A process that only got the same number: here that of this test
    let other = serde_json::json!({"pid": std::process::id(), "started": "1"});
    std::fs::write(&record, other.to_string()).unwrap();
    assert!(matches!(
        home.servers.kill(NAME),
        Err(ServerError::NotRunning(_))
    ));
    let unknown = serde_json::json!({"pid": std::process::id(), "started": null});
    std::fs::write(&record, unknown.to_string()).unwrap();
    let refused = home.servers.kill(NAME).unwrap_err();
    assert!(matches!(
        refused,
        ServerError::Orphaned {
            verified: false,
            ..
        }
    ));
    assert!(refused.to_string().contains("java.json"));

    std::fs::write(&record, java).unwrap();
    home.servers.kill(NAME).unwrap();
    let status = home.servers.status(NAME).unwrap();
    assert_eq!(status.state, ServerState::Crashed);
    assert!(status.exit.unwrap().contains("background process"));
    home.start();
    home.servers.connect(NAME).unwrap().stop().unwrap();
    home.ended(true);
}

fn a_deaf_server_can_be_killed() {
    let mut home = Home::new("deaf");
    home.mode("deaf");
    home.start();
    let client = home.servers.connect(NAME).unwrap();
    // More than a pipe holds: refused at last, and never in the way
    let long = "x".repeat(4000);
    let refused = (0..1000).any(|_| client.send(&long).is_err());
    assert!(refused);
    client.stop().unwrap();
    home.wait_for(ServerState::Stopping);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(home.state(), ServerState::Stopping);
    home.servers.kill(NAME).unwrap();
    home.ended(true);
    assert_eq!(home.state(), ServerState::Stopped);
}

fn what_prevents_a_start() {
    let mut home = Home::new("prevented");
    let server = home.server();
    let port = server.properties().unwrap().port().unwrap();
    let taken = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let error = home.servers.check_start(NAME).unwrap_err();
    assert!(matches!(error, ServerError::PortInUse { .. }), "{error}");
    assert!(error.to_string().contains(&port.to_string()));
    // The background process says the same where it can be found
    home.spawn();
    home.ended(false);
    assert_eq!(home.state(), ServerState::Crashed);
    let log = std::fs::read_to_string(server.console_log()).unwrap();
    assert!(log.contains("already in use"), "{log}");
    drop(taken);

    let mut properties = server.properties().unwrap();
    // Reserved for documentation: no computer has it
    properties.set_address(&Address::Custom("192.0.2.1".into()));
    server.save_properties(&properties).unwrap();
    let error = home.servers.check_start(NAME).unwrap_err();
    assert!(matches!(error, ServerError::InvalidSettings(_)), "{error}");
    properties.set_address(&Address::Localhost);
    server.save_properties(&properties).unwrap();
    home.servers.check_start(NAME).unwrap();

    for refused in ["eula=false\n", "#eula=true\n", ""] {
        std::fs::write(home.path("eula.txt"), refused).unwrap();
        assert!(matches!(
            home.servers.check_start(NAME),
            Err(ServerError::EulaNotAccepted(_))
        ));
    }
    home.spawn();
    home.ended(false);
    assert_eq!(home.starts(), 0);
    assert_eq!(
        std::fs::read_to_string(home.path("eula.txt")).unwrap(),
        "",
        "accepted by itself"
    );
    server.accept_eula().unwrap();

    // Another version than the installed one
    let mut server = home.server();
    server.config.version_id = "test-other".into();
    home.servers.save(&server).unwrap();
    home.spawn();
    home.ended(false);
    let log = std::fs::read_to_string(server.console_log()).unwrap();
    assert!(log.contains("test-other is not installed"), "{log}");
}

fn files_are_installed_once() {
    let tmp = TempDir::new("install");
    let servers = Servers::at(tmp.join("servers"));
    let web = http::Server::start(|_, stream| http::ok(stream, b"abc"));
    let id = "test-install";
    write_version(id, &web, Some(3));
    let create = |name: &str, id: &str| {
        let mut config = ServerConfig::new(id);
        config.java = Some(std::env::current_exe().unwrap());
        let made = servers.create(name, &config, &Properties::new_server());
        made.unwrap()
    };
    let install = |name: &str| {
        let events = std::sync::Mutex::new(Vec::new());
        let result = block_on(servers.install(name, |event| {
            if let ServerEvent::DownloadingServer { version, bytes } = event {
                events.lock().unwrap().push((version, bytes));
            }
        }));
        (result, events.into_inner().unwrap())
    };
    let mut server = create(NAME, id);
    let jar = server.dir.join("server.jar");
    let (result, events) = install(NAME);
    result.unwrap();
    assert_eq!(events, [(id.to_string(), Some(3))]);
    assert_eq!(std::fs::read(&jar).unwrap(), b"abc");
    let (result, events) = install(NAME);
    result.unwrap();
    assert!(events.is_empty());
    assert_eq!(web.hits(), 1);
    // A damaged one is replaced
    std::fs::write(&jar, "abd").unwrap();
    install(NAME).0.unwrap();
    assert_eq!(std::fs::read(&jar).unwrap(), b"abc");
    assert_eq!(web.hits(), 2);

    server.config.java = Some(tmp.join("no-such-java"));
    servers.save(&server).unwrap();
    assert!(matches!(install(NAME).0, Err(ServerError::Java(_))));

    write_version("test-old", &web, None);
    create("old", "test-old");
    let error = install("old").0.unwrap_err();
    assert!(matches!(error, ServerError::NoServerFile(_)));
    assert!(error.to_string().contains("1.2.5"));

    write_version("test-size", &web, Some(4));
    let cut = create("cut", "test-size");
    assert!(matches!(install("cut").0, Err(ServerError::Download(_))));
    assert!(!cut.dir.join("server.jar").exists());
    let left = std::fs::read_dir(&cut.dir).unwrap().count();
    assert_eq!(left, 2, "leftovers of the download");
}

fn icons_leave_the_users_picture_alone() {
    let picture = |size: u8, more: u8| {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend([0, 0, 0, size, 0, 0, 0, size, more]);
        png
    };
    let dir = icons::icons_dir();
    // The home of the tests, not of the user
    assert!(dir.starts_with(std::env::var_os("HOME").unwrap()));
    for (name, content) in [
        ("grass", picture(64, 1)),
        ("stone", picture(64, 2)),
        ("big", picture(128, 0)),
        ("unknown", picture(64, 3)),
    ] {
        common::write_file(&dir.join(format!("{name}.png")), &content);
    }
    let tmp = TempDir::new("icons");
    let servers = Servers::at(tmp.join("servers"));
    let server = servers
        .create(
            "my",
            &ServerConfig::new("1.21.1"),
            &Properties::new_server(),
        )
        .unwrap();
    let file = server.dir.join("server-icon.png");
    let set = |icon| servers.set_icon("my", icon).unwrap();
    let read = || std::fs::read(&file).unwrap();

    assert_eq!(
        servers.icon_path("my").unwrap(),
        Some(dir.join("unknown.png"))
    );
    assert!(servers.set_icon("my", Some("missing")).is_err());
    assert_eq!(set(None), ServerIcon::NothingToCopy);
    assert_eq!(set(Some("unknown")), ServerIcon::NothingToCopy);
    assert!(!file.exists());

    assert_eq!(set(Some("grass")), ServerIcon::Copied);
    assert_eq!(read(), picture(64, 1));
    assert_eq!(set(Some("stone")), ServerIcon::Copied);
    assert_eq!(read(), picture(64, 2));
    servers.save(&server).unwrap();
    assert_eq!(set(Some("grass")), ServerIcon::Copied);

    assert_eq!(set(Some("big")), ServerIcon::WrongSize);
    assert!(!file.exists());
    assert_eq!(servers.icon("my").unwrap().as_deref(), Some("big"));
    assert_eq!(servers.icon_path("my").unwrap(), Some(dir.join("big.png")));

    assert_eq!(set(Some("grass")), ServerIcon::Copied);
    assert_eq!(set(None), ServerIcon::NothingToCopy);
    assert!(!file.exists());

    // Put there or changed by the user: neither replaced nor removed
    assert_eq!(set(Some("grass")), ServerIcon::Copied);
    std::fs::write(&file, b"mine").unwrap();
    for icon in [Some("stone"), Some("big"), Some("unknown"), None] {
        assert_eq!(set(icon), ServerIcon::KeptOwn);
        assert_eq!(read(), b"mine");
    }
    assert_eq!(servers.icon_path("my").unwrap(), Some(file.clone()));

    #[cfg(unix)]
    {
        std::fs::remove_file(&file).unwrap();
        assert_eq!(set(Some("grass")), ServerIcon::Copied);
        let target = tmp.write("linked.png", &picture(64, 1));
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(&target, &file).unwrap();
        assert_eq!(set(Some("stone")), ServerIcon::KeptOwn);
        assert!(file.is_symlink());
        assert_eq!(std::fs::read(&target).unwrap(), picture(64, 1));
    }

    let config = server.dir.join("rml-server.json");
    std::fs::write(&config, r#"{"version_id":"1.21.1","icon":"../x"}"#).unwrap();
    assert!(matches!(
        servers.icon("my"),
        Err(ServerError::InvalidSettings(_))
    ));
    set(None);
    assert_eq!(servers.icon("my").unwrap(), None);
}

fn clean_keeps_the_java_of_servers() {
    // `clean` looks where paths.json points, so this one server is in the home
    let servers = Servers::load().unwrap();
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    assert!(servers.root().starts_with(&home));
    let web = http::Server::start(|_, stream| http::ok(stream, b"abc"));
    write_version("test-clean", &web, Some(3));
    let tmp = TempDir::new("clean");
    // A version that needs another Java, as there has to be one
    tmp.write(
        "versions/1.20.1/1.20.1.json",
        br#"{"id":"1.20.1","javaVersion":{"component":"java-runtime-game","majorVersion":98}}"#,
    );
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    for java in ["test", "game", "chosen", "unused"] {
        for (file, content) in [
            (".manifest.json", "{}"),
            (".version", "1"),
            (&format!("bin/{exe}"), "java"),
        ] {
            tmp.write(
                &format!("runtime/java-runtime-{java}/{file}"),
                content.as_bytes(),
            );
        }
    }
    let root = tmp.path().canonicalize().unwrap();
    let dirs = CleanDirs {
        versions: root.join("versions"),
        libs: root.join("libs"),
        assets: root.join("assets"),
        runtime: root.join("runtime"),
        auth: root.join("auth"),
    };
    let unused = || {
        let instances = Instances::at(root.join("instances"));
        let plan = plan_cleanup(&instances, &dirs, &CleanOptions::default()).unwrap();
        let refused = plan.refused.iter().any(|(c, _)| *c == CleanCategory::Java);
        let mut java: Vec<String> = plan
            .items
            .iter()
            .filter(|item| item.category == CleanCategory::Java)
            .map(|item| item.path.file_name().unwrap().to_string_lossy().into())
            .collect();
        java.sort();
        (refused, java)
    };
    let mut config = ServerConfig::new("test-clean");
    config.java = Some(std::env::current_exe().unwrap());
    let mut server = servers
        .create("keeps", &config, &Properties::new_server())
        .unwrap();
    block_on(servers.install("keeps", |_| {})).unwrap();
    server.config.java = Some("java-runtime-chosen".into());
    servers.save(&server).unwrap();
    assert_eq!(unused(), (false, vec!["java-runtime-unused".to_string()]));

    // A server that cannot be read may need any of them
    std::fs::write(server.dir.join("rml-server.json"), "{").unwrap();
    assert_eq!(unused(), (true, Vec::new()));
    std::fs::remove_dir_all(&server.dir).unwrap();
    assert_eq!(unused().1.len(), 3);
}

const WAIT: Duration = Duration::from_secs(20);

fn commands(home: &Home) -> Vec<String> {
    let text = std::fs::read_to_string(home.path("commands")).unwrap_or_default();
    let commands = text.lines().map(str::to_string).collect();
    let _ = std::fs::remove_file(home.path("commands"));
    commands
}

/// The server reads what was typed a moment after it was.
fn saving_again(home: &Home) {
    until("not saving again", || {
        std::fs::read_to_string(home.path("commands")).is_ok_and(|text| text.ends_with("save-on\n"))
    });
}

fn level(home: &Home) -> String {
    std::fs::read_to_string(home.path("world/level.dat")).unwrap()
}

fn a_running_server_is_backed_up_and_restored() {
    let mut home = Home::new("backup");
    let none = home.servers.backup(NAME, None, WAIT).unwrap_err();
    assert!(matches!(none, ServerError::World(_)), "{none}");
    home.start();
    std::fs::write(home.path("world/level.dat"), "first").unwrap();
    let made = home.servers.backup(NAME, None, WAIT).unwrap();
    assert!(!made.saving_was_off);
    assert!(made.backup.path.is_file());
    saving_again(&home);
    assert_eq!(commands(&home), ["save-off", "save-all flush", "save-on"]);
    assert_eq!(home.servers.backups(NAME).unwrap().len(), 1);
    assert!(matches!(
        home.servers.restore(NAME, None),
        Err(ServerError::AlreadyRunning(_))
    ));

    home.servers.connect(NAME).unwrap().stop().unwrap();
    home.ended(true);
    assert_eq!(level(&home), "saved");
    let restored = home.servers.restore(NAME, Some(&made.backup.id)).unwrap();
    assert!(restored.replaced.is_some());
    assert_eq!(level(&home), "first");
    assert_eq!(home.state(), ServerState::Stopped);

    // Before a start: only when set, and only a changed world
    assert!(home.servers.backup_before_start(NAME).unwrap().is_none());
    let mut server = home.server();
    server.config.backup_before_start = Some(1);
    home.servers.save(&server).unwrap();
    std::fs::write(home.path("world/level.dat"), "second").unwrap();
    assert!(home.servers.backup_before_start(NAME).unwrap().is_some());
    assert!(home.servers.backup_before_start(NAME).unwrap().is_none());
    // Kept: the manual one, that of the restore, and one for the starts
    assert_eq!(home.servers.backups(NAME).unwrap().len(), 3);
    let kept = home.servers.backup(NAME, Some(1), WAIT).unwrap();
    assert_eq!(kept.removed, 3);
    home.start();
    home.servers.connect(NAME).unwrap().stop().unwrap();
    home.ended(true);
}

/// Makes the installed server one of `core`, without its download.
fn a_save_typed_before_is_not_that_of_the_backup() {
    let mut home = Home::new("save_before");
    home.mode("saves_slowly");
    home.start();
    home.send("save-all").unwrap();
    home.servers
        .backup(NAME, None, Duration::from_secs(30))
        .unwrap();
    saving_again(&home);
    // Both saves were done before saving was turned on again
    let log = std::fs::read_to_string(home.server().console_log()).unwrap();
    let before = log.split("> save-on").next().unwrap();
    assert_eq!(before.matches("Saved the game").count(), 2, "{log}");
}

fn set_core(home: &Home, core: &str) {
    for (file, key) in [
        ("rml-server.json", None),
        ("rml-host/installed.json", Some("7")),
    ] {
        let path = home.path(file);
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        json["core"] = core.into();
        if let Some(build) = key {
            json["build"] = build.into();
        }
        std::fs::write(&path, json.to_string()).unwrap();
    }
}

fn servers_made_from_bukkit_have_folders_beside_the_world() {
    let mut home = Home::new("bukkit");
    set_core(&home, "paper");
    home.start();
    let status = home.servers.status(NAME).unwrap();
    assert_eq!(status.core, ServerCore::Paper);
    assert_eq!(status.build.as_deref(), Some("7"));
    let started = std::fs::read_to_string(home.path("starts")).unwrap();
    assert!(started.contains("-Dterminal.jline=false"), "{started}");
    let nether = home.path("world_nether/DIM-1/region/r.0.0.mca");
    common::write_file(&nether, b"first");
    common::write_file(&home.path("world/level.dat"), b"first");
    let made = home.servers.backup(NAME, None, WAIT).unwrap();
    saving_again(&home);
    assert_eq!(commands(&home), ["save-off", "save-all flush", "save-on"]);
    home.servers.connect(NAME).unwrap().stop().unwrap();
    home.ended(true);

    std::fs::write(&nether, "second").unwrap();
    common::write_file(&home.path("world_the_end/DIM1/region/r.0.0.mca"), b"new");
    let done = home.servers.restore(NAME, Some(&made.backup.id)).unwrap();
    assert!(done.untouched.is_empty());
    assert_eq!(std::fs::read(&nether).unwrap(), b"first");
    // There was none
    assert!(!home.path("world_the_end").exists());
    home.servers
        .restore(NAME, Some(&done.replaced.unwrap().id))
        .unwrap();
    assert_eq!(std::fs::read(&nether).unwrap(), b"second");
    assert!(home.path("world_the_end/DIM1/region/r.0.0.mca").is_file());

    // It has no command to save
    set_core(&home, "folia");
    home.start();
    let refused = home.servers.backup(NAME, None, WAIT).unwrap_err();
    assert!(refused.to_string().contains("Folia"), "{refused}");
    home.servers.connect(NAME).unwrap().stop().unwrap();
    home.ended(true);
    home.servers.backup(NAME, None, WAIT).unwrap();
}

fn saving_is_turned_on_again_whatever_happens() {
    let mut home = Home::new("saving");
    home.start();
    let paused = ["save-off", "save-all flush", "save-on"];

    home.mode("never_saves");
    let late = home.servers.backup(NAME, None, Duration::from_secs(1));
    let late = late.unwrap_err().to_string();
    assert!(late.contains("within 1 seconds"), "{late}");
    saving_again(&home);
    assert_eq!(commands(&home), paused);
    assert!(home.servers.backups(NAME).unwrap().is_empty());

    // The copy fails
    home.mode("");
    std::fs::write(home.path("rml-backups"), "in the way").unwrap();
    assert!(home.servers.backup(NAME, None, WAIT).is_err());
    saving_again(&home);
    assert_eq!(commands(&home), paused);
    std::fs::remove_file(home.path("rml-backups")).unwrap();

    // Turned off by whoever runs it: left off
    home.mode("was_off");
    let made = home.servers.backup(NAME, None, WAIT).unwrap();
    assert!(made.saving_was_off);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(commands(&home), paused[..2]);

    // Whoever asked is gone at once
    home.mode("saves_slowly");
    let (port, key) = home.access();
    let asking = serde_json::json!({"op": "backup", "key": key, "wait": 20_000});
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(format!("{asking}\n").as_bytes()).unwrap();
    drop(stream);
    until("not paused", || home.path("commands").is_file());
    until("not saving again", || {
        std::fs::read_to_string(home.path("commands")).is_ok_and(|text| text.ends_with("save-on\n"))
    });
    assert_eq!(commands(&home), paused);
    assert_eq!(home.servers.backups(NAME).unwrap().len(), 2);

    // A server that stops during the pause gives no backup
    home.mode("never_saves");
    let client = home.servers.connect(NAME).unwrap();
    std::thread::scope(|scope| {
        let backup = scope.spawn(|| home.servers.backup(NAME, None, WAIT));
        until("not paused", || home.path("commands").is_file());
        client.stop().unwrap();
        assert!(backup.join().unwrap().is_err());
    });
    home.ended(true);
    assert_eq!(home.servers.backups(NAME).unwrap().len(), 2);
}

fn players_are_managed() {
    let mut home = Home::new("players");
    let act = |home: &Home, action, who: &str, reason| {
        home.servers.player_action(NAME, action, Some(who), reason)
    };
    std::fs::write(home.path("ops.json"), r#"[{"name":"Alex","level":4}]"#).unwrap();
    assert!(act(&home, PlayerAction::Op, "Steve", None).is_err());
    home.start();
    for forged in ["a b", "@a", "Steve\nstop", ""] {
        assert!(act(&home, PlayerAction::Op, forged, None).is_err());
    }
    assert!(act(&home, PlayerAction::Ban, "Steve", Some("x\nop Eve")).is_err());
    let sent = act(&home, PlayerAction::Kick, "Steve", Some("bye now")).unwrap();
    assert!(matches!(sent, PlayerDone::Sent(_)));
    // The file is there a moment before the line in it
    until("not sent", || {
        std::fs::read_to_string(home.path("commands")).is_ok_and(|text| text.ends_with('\n'))
    });
    assert_eq!(commands(&home), ["kick Steve bye now"]);
    home.servers.connect(NAME).unwrap().stop().unwrap();
    home.ended(true);
    let removed = act(&home, PlayerAction::Deop, "Alex", None).unwrap();
    assert_eq!(removed, PlayerDone::Removed);
    assert!(home.server().players(PlayerList::Ops).unwrap().is_empty());
}

fn a_version_change_keeps_or_replaces_all() {
    let mut home = Home::new("version");
    let current = home.server().config.version_id;
    let web = http::Server::start(|_, stream| http::ok(stream, b"abc"));
    write_version_of("test-newer", &web, Some(3), "2025-05-05T00:00:00+00:00");
    write_version_of("test-broken", &web, Some(4), "2025-05-05T00:00:00+00:00");
    write_version_of("test-older", &web, Some(3), "2020-05-05T00:00:00+00:00");
    home.start();
    let change = |home: &Home, to: &str, allow| {
        block_on(home.servers.change_version(NAME, to, allow, |_| {}))
    };
    assert!(matches!(
        change(&home, "test-newer", false),
        Err(ServerError::AlreadyRunning(_))
    ));
    home.servers.connect(NAME).unwrap().stop().unwrap();
    home.ended(true);

    assert!(matches!(
        change(&home, "test-broken", false),
        Err(ServerError::Download(_))
    ));
    assert_eq!(home.server().config.version_id, current);
    assert!(home.servers.backups(NAME).unwrap().is_empty());
    home.start();
    home.servers.connect(NAME).unwrap().stop().unwrap();
    home.ended(true);

    let older = change(&home, "test-older", false).unwrap_err();
    assert!(matches!(older, ServerError::Downgrade { .. }), "{older}");
    let done = change(&home, "test-newer", false).unwrap();
    assert!(done.backup.is_some());
    assert_eq!(home.server().config.version_id, "test-newer");
    let back = change(&home, "test-older", true).unwrap();
    assert_eq!(back.from, "test-newer");
    assert_eq!(home.servers.backups(NAME).unwrap().len(), 2);
    home.start();
    home.servers.connect(NAME).unwrap().stop().unwrap();
    home.ended(true);
}

fn data_packs_are_added_and_removed() {
    let home = Home::new("datapacks");
    let file = home.tmp.join("pack.zip");
    let zip_with = |name: &str| {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"{}").unwrap();
        zip.finish().unwrap();
    };
    zip_with("other.txt");
    let server = home.server();
    assert!(server.add_datapack(&file).is_err());
    zip_with("pack.mcmeta");
    server.add_datapack(&file).unwrap();
    assert!(server.add_datapack(&file).is_err());
    let names = || -> Vec<(String, bool)> {
        let packs = server.datapacks().unwrap();
        packs.into_iter().map(|p| (p.name, p.enabled)).collect()
    };
    server.set_datapack("pack", false).unwrap();
    assert_eq!(names(), [("pack.zip".to_string(), false)]);
    assert!(home.path("world/datapacks/pack.zip.disabled").is_file());
    server.set_datapack("pack.zip", true).unwrap();
    server.remove_datapack("pack").unwrap();
    assert_eq!(
        std::fs::read_dir(home.path("world/datapacks"))
            .unwrap()
            .count(),
        0
    );
    assert!(server.remove_datapack("../server.jar").is_err());
    assert!(home.path("server.jar").is_file());

    // Before 1.13 there are none
    let web = http::Server::start(|_, stream| http::ok(stream, b"abc"));
    write_version_of("test-1.12", &web, Some(3), "2017-06-02T00:00:00+00:00");
    block_on(home.servers.change_version(NAME, "test-1.12", true, |_| {})).unwrap();
    let error = home.server().add_datapack(&file).unwrap_err();
    assert!(error.to_string().contains("1.13"), "{error}");
}

#[cfg(unix)]
fn signals_stop_the_server() {
    let mut home = with_restarts("signals", "");
    for signal in [libc::SIGHUP, libc::SIGTERM, libc::SIGINT] {
        home.start();
        let _ = std::fs::remove_file(home.path("world/level.dat"));
        let pid = home.hosts.last().unwrap().id() as libc::pid_t;
        // SAFETY: no memory is involved; our own child, not yet waited for
        assert_eq!(unsafe { libc::kill(pid, signal) }, 0);
        home.ended(true);
        assert!(home.path("world/level.dat").exists(), "{signal}");
        assert_eq!(home.state(), ServerState::Stopped);
    }
    assert_eq!(home.starts(), 3);
}

fn a_crash_is_explained() {
    let temp = TempDir::new("srv_diagnose");
    let servers = Servers::at(temp.join("servers"));
    servers
        .create(
            "my",
            &ServerConfig::new("1.21.1"),
            &Properties::new_server(),
        )
        .unwrap();
    assert!(servers.crash_report("my").unwrap().sources.is_empty());
    assert!(matches!(
        servers.crash_report("none"),
        Err(ServerError::NotFound(_))
    ));
    let report = |log: &str| {
        temp.write("servers/my/logs/latest.log", log.as_bytes());
        servers.crash_report("my").unwrap().analysis.findings
    };
    let found = |log: &str| -> Vec<CrashCause> { report(log).iter().map(|f| f.cause).collect() };

    for (log, cause) in [
        (
            "[10:00:00] [Server thread/WARN]: **** FAILED TO BIND TO PORT!",
            CrashCause::PortInUse,
        ),
        (
            "[10:00:00] [main/INFO]: You need to agree to the EULA in order to run the server.",
            CrashCause::Eula,
        ),
        (
            "net.minecraft.util.DirectoryLock$LockException: /s/world/session.lock: already locked\n\
             [10:00:00] [Server thread/ERROR]: Failed to load level",
            CrashCause::SessionLock,
        ),
        (
            "java.lang.UnsupportedClassVersionError: a/B has been compiled by a more recent \
             version (class file version 65.0), this version only recognizes class file \
             versions up to 61.0",
            CrashCause::WrongJava,
        ),
        (
            "[10:00:00] [Server thread/ERROR]: java.lang.OutOfMemoryError: Java heap space",
            CrashCause::OutOfMemory,
        ),
        (
            "[10:00:00] [Server thread/ERROR]: Failed to load level",
            CrashCause::CorruptWorld,
        ),
    ] {
        let causes = found(log);
        assert_eq!(causes.first(), Some(&cause), "{log}");
        assert_eq!(causes.len(), 1, "{log}: {causes:?}");
    }

    let plugins = report(
        "[10:00:00 ERROR]: Could not load 'plugins/Shop-1.0.jar' in folder 'plugins'\n\
         org.bukkit.plugin.UnknownDependencyException: Unknown/missing dependency plugins: \
         [Vault]. Please download and install these plugins to run 'Shop'.\n\
         [10:00:01 ERROR]: Error occurred while enabling Maps v2 (Is it up to date?)",
    );
    let named: Vec<_> = plugins.iter().map(|f| (f.cause, f.mods.clone())).collect();
    assert_eq!(
        named,
        [
            (CrashCause::MissingDependency, vec!["Shop-1.0.jar".into()]),
            (CrashCause::BrokenPlugin, vec!["Maps".into()]),
        ]
    );
    assert!(plugins[0].summary.contains("Vault"));
    assert!(plugins[0].evidence.contains("UnknownDependencyException"));
    assert!(plugins.iter().all(|f| f.command.is_none()));

    // Players cannot make up a cause
    let chat = "[10:00:00] [Server thread/INFO]: <Steve> FAILED TO BIND TO PORT\n\
                [10:00:00] [Server thread/INFO]: [Not Secure] <Steve> java.lang.OutOfMemoryError";
    assert_eq!(found(chat), []);

    // The crash report counts too, and the console of rml
    temp.write("servers/my/logs/latest.log", b"");
    temp.write(
        "servers/my/logs/rml-console.log",
        b"[rml] port 25565 of 127.0.0.1 is already in use: stop what uses it or choose another port\n",
    );
    temp.write(
        "servers/my/crash-reports/crash-1-server.txt",
        b"Description: Exception in server tick loop\njava.lang.OutOfMemoryError: Java heap space\n",
    );
    let causes: Vec<_> = servers.crash_report("my").unwrap().analysis.findings;
    let causes: Vec<_> = causes.iter().map(|f| f.cause).collect();
    assert!(causes.contains(&CrashCause::PortInUse), "{causes:?}");
    assert!(causes.contains(&CrashCause::OutOfMemory), "{causes:?}");
}

fn lan_addresses_follow_server_ip() {
    let temp = TempDir::new("srv_lan");
    let servers = Servers::at(temp.join("servers"));
    let mut properties = Properties::new_server();
    let server = servers
        .create("my", &ServerConfig::new("1.21.1"), &properties)
        .unwrap();
    assert_eq!(server.lan_addresses().unwrap(), []);
    properties.set("server-port", "25570");
    for (address, wanted) in [
        ("192.168.7.2", vec!["192.168.7.2:25570"]),
        ("mc.example.org", vec![]),
        ("127.0.0.2", vec![]),
    ] {
        properties.set("server-ip", address);
        server.save_properties(&properties).unwrap();
        let found: Vec<String> = server
            .lan_addresses()
            .unwrap()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(found, wanted, "{address}");
    }
    properties.set("server-ip", "");
    server.save_properties(&properties).unwrap();
    let all = server.lan_addresses().unwrap();
    assert!(all.iter().all(|address| address.port() == 25570));
    properties.set("server-port", "x");
    server.save_properties(&properties).unwrap();
    assert!(server.lan_addresses().is_err());
}

fn a_pending_restart_is_told() {
    let mut home = Home::new("pending");
    let pending = |home: &Home| home.servers.pending_restart(NAME).unwrap();
    assert_eq!(pending(&home), PendingRestart::NotRunning);
    home.start();
    let changes = |home: &Home| match pending(home) {
        PendingRestart::Changes {
            properties,
            settings,
        } => (properties, settings),
        other => panic!("{other:?}"),
    };
    assert_eq!(changes(&home), (vec![], vec![]));

    let mut server = home.server();
    let mut properties = server.properties().unwrap();
    properties.set("rcon.password", "hunter2");
    server.save_properties(&properties).unwrap();
    server.config.ram = Some("2G".into());
    home.servers.save(&server).unwrap();
    assert_eq!(
        changes(&home),
        (vec!["rcon.password".into()], vec!["ram".into()])
    );
    assert!(!format!("{:?}", pending(&home)).contains("hunter2"));

    // As a server started by an older rml
    std::fs::remove_file(home.path("rml-host/started.json")).unwrap();
    assert_eq!(pending(&home), PendingRestart::Unknown);
    home.servers.connect(NAME).unwrap().stop().unwrap();
    home.ended(true);
    assert_eq!(pending(&home), PendingRestart::NotRunning);
}
