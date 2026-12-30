//! The state of a game and its way to a pretended Discord. The rest of the
//! connection is tested in `src/extra/discord/tests.rs`, at a quicker pace.
#![cfg(feature = "discord")]

mod common;
#[path = "common/discord.rs"]
mod fake;

use std::io::Write;
use std::time::{Duration, Instant};

use common::TempDir;
use fake::{Discord, Event, Manner, place};
use rmlib::core::run::ServerAddress;
use rmlib::core::version::install::{InstallEvent, InstallStage};
use rmlib::extra::discord::{Activity, GameState, GameTracker, LogTail, Players, Presence};
use rmlib::extra::instances::{Loader, PlayEvent};

fn on(address: &str) -> GameState {
    GameState::Multiplayer {
        address: address.parse().unwrap(),
    }
}

fn states(lines: &[&str]) -> Vec<GameState> {
    let mut tracker = GameTracker::new();
    lines
        .iter()
        .map(|line| {
            let before = tracker.state().clone();
            let changed = tracker.line(line);
            assert_eq!(changed, before != *tracker.state(), "{line}");
            tracker.state().clone()
        })
        .collect()
}

#[test]
fn a_game_is_followed_from_installation_to_exit() {
    let mut tracker = GameTracker::default();
    assert_eq!(*tracker.state(), GameState::Loading);
    assert!(!tracker.event(&PlayEvent::MissingFiles("Java 21".into())));
    assert_eq!(*tracker.state(), GameState::Loading);
    assert!(tracker.event(&PlayEvent::ResolvingLoader(Loader::Fabric)));
    assert_eq!(*tracker.state(), GameState::Installing);
    let progress = InstallEvent::Progress {
        stage: InstallStage::Assets,
        done: 1,
        total: 2,
        errors: 0,
    };
    assert!(!tracker.event(&PlayEvent::Install(progress)), "no change");
    assert!(tracker.started());
    assert!(!tracker.started());
    assert!(
        tracker.line("[Server thread/INFO]: Starting integrated minecraft server version 1.21")
    );
    assert!(tracker.exited());
    assert_eq!(*tracker.state(), GameState::Exited);
}

#[test]
fn worlds_and_servers_of_new_versions() {
    let lines = [
        "[12:00:00] [Render thread/INFO]: Setting user: Steve",
        "[12:00:00] [Render thread/INFO]: Sound engine started",
        "[12:00:01] [Server thread/INFO]: Starting integrated minecraft server version 26.2",
        "[12:00:02] [Server thread/INFO]: Steve joined the game",
        "[12:00:03] [Server thread/INFO]: Started serving on 54321",
        "[12:00:03] [Render thread/INFO]: Sound engine started",
        "[12:00:04] [Server thread/INFO]: Stopping singleplayer server as player logged out",
        "[12:00:05] [Server thread/INFO]: Stopping server",
        "[12:00:06] [Render thread/INFO]: Connecting to play.example.org, 25565",
        "[12:00:07] [Render thread/WARN]: Client disconnected with reason: Disconnected",
        "[12:00:08] [Render thread/INFO]: Connecting to 2001:db8::1, 25566",
        "[12:00:09] [Render thread/INFO]: Connecting to other.example.org, 1",
        "[12:00:10] [Server Connector #3/ERROR]: Couldn't connect to server",
    ];
    use GameState::{Loading, Menu, Singleplayer};
    assert_eq!(
        states(&lines),
        [
            Loading,
            Menu,
            Singleplayer,
            Singleplayer,
            Singleplayer,
            Singleplayer,
            Singleplayer,
            Menu,
            on("play.example.org:25565"),
            Menu,
            on("[2001:db8::1]:25566"),
            on("other.example.org:1"),
            Menu,
        ]
    );
}

#[test]
fn the_menu_opens_after_the_sound_or_without_it() {
    use GameState::{Loading, Menu};
    for loaded in [
        "[12:00:00] [Sound Library Loader/INFO]: Sound engine started",
        "[12:00:00] [Render thread/ERROR]: Error starting SoundSystem. Turning off sounds & music",
        "[27Dec2026 12:00:06.001] [Render thread/INFO] [net.minecraft.client.sounds.SoundEngine/SOUNDS]: Sound engine started",
    ] {
        assert_eq!(states(&[loaded]), [Menu], "{loaded}");
    }
    for other in [
        "[12:00:00] [Render thread/INFO]: [CHAT] Sound engine started",
        "[12:00:00] [Render thread/INFO]: Sound engine started by Steve",
        "[12:00:00] [Server thread/INFO]: Sound engine started",
        "Sound engine started",
    ] {
        assert_eq!(states(&[other]), [Loading], "{other}");
    }
}

#[test]
fn worlds_and_servers_of_old_versions_and_other_loaders() {
    use GameState::{Menu, Singleplayer};
    // 1.7 to 1.12
    let lines = [
        "[12:00:01] [Server thread/INFO]: Starting integrated minecraft server version 1.7.10",
        "[12:00:05] [Server thread/INFO]: Stopping server",
        "[12:00:06] [Client thread/INFO]: Connecting to play.example.org, 25565",
    ];
    let expected = [Singleplayer, Menu, on("play.example.org:25565")];
    assert_eq!(states(&lines), expected);
    // 1.5 to 1.6.4
    let lines = [
        "2013-06-30 12:33:21 [SERVER] [INFO] Starting integrated minecraft server version 1.6.1",
        "2013-06-30 13:05:35 [SERVER] [INFO] Stopping server",
        "2013-06-30 13:05:36 [CLIENT] [INFO] Connecting to play.example.org, 25565",
    ];
    assert_eq!(states(&lines), expected);
    // NeoForge in the terminal, then in its log
    let lines = [
        "[12:00:01] [Server thread/INFO] [minecraft/IntegratedServer]: Starting integrated minecraft server version 1.21.1",
        "[27Dec2026 12:00:05.120] [Server thread/INFO] [net.minecraft.server.MinecraftServer/]: Stopping server",
        "[27Dec2026 12:00:06.001] [Render thread/INFO] [net.minecraft.client.gui.screens.ConnectScreen/]: Connecting to play.example.org, 25565",
    ];
    assert_eq!(states(&lines), expected);
}

#[test]
fn chat_and_mods_change_nothing() {
    let words = [
        "Connecting to evil.example.org, 25565",
        "Starting integrated minecraft server version 26.2",
        "Stopping server",
        "Client disconnected with reason: Disconnected",
        "Couldn't connect to server",
        "[12:00:00] [Server thread/INFO]: Stopping server",
    ];
    let world = "[Server thread/INFO]: Starting integrated minecraft server version 26.2";
    let server = "[Render thread/INFO]: Connecting to play.example.org, 25565";
    for text in words {
        let lines = [
            format!("[12:00:00] [Render thread/INFO]: [CHAT] <Steve> {text}"),
            format!("[12:00:00] [Render thread/INFO]: [CHAT] {text}"),
            format!("[12:00:00] [Render thread/INFO]: [System] [CHAT] {text}"),
            format!("[12:00:00] [Render thread/INFO]: [Not Secure] [CHAT] <Steve> {text}"),
            format!("[12:00:00] [Server thread/INFO]: <Steve> {text}"),
            format!("[12:00:00] [Server thread/INFO]: [Steve] {text}"),
            format!("[12:00:00] [Server thread/INFO]: [Not Secure] <Steve> {text}"),
            format!("[12:00:00] [Server thread/INFO] [minecraft/MinecraftServer]: <Steve> {text}"),
            format!("[12:00:00] [Render thread/INFO]: [STDOUT]: {text}"),
            format!("[12:00:00] [Render thread/INFO] [some.mod.Main/]: {text}"),
            format!("[12:00:00] [Server thread/INFO] [some.mod.Main/]: {text}"),
            format!("2013-06-30 12:33:21 [CLIENT] [INFO] [CHAT] <Steve> {text}"),
            format!("2013-06-30 12:33:21 [SERVER] [INFO] <Steve> {text}"),
            format!("<Steve> {text}"),
        ];
        for (first, state) in [
            (world, GameState::Singleplayer),
            (server, on("play.example.org:25565")),
        ] {
            let mut tracker = GameTracker::new();
            assert!(tracker.line(first));
            for line in &lines {
                assert!(!tracker.line(line), "{line}");
                assert_eq!(*tracker.state(), state, "{line}");
            }
        }
    }
}

#[test]
fn a_thread_says_only_what_is_its_own() {
    let mut tracker = GameTracker::new();
    for line in [
        // A world where a data pack took the name out of the chat
        "[Server thread/INFO]: Connecting to evil.example.org, 25565",
        "[Render thread/INFO]: Starting integrated minecraft server version 26.2",
        "[Render thread/INFO]: Connecting to remote control server 25565",
        "[Render thread/INFO]: Connecting to a b, 25565",
        "[Render thread/INFO]: Connecting to , 25565",
        "[Render thread/INFO]: Connecting to example.org, 65536",
        "[Render thread/INFO]: Connecting to example.org",
        "2013-06-30 13:05:35 [SERVER] [INFO] Connecting to example.org, 1",
        "[Render thread]: Connecting to example.org, 1",
        "[12:00:00] [Render thread/INFO] Connecting to example.org, 1",
        "[12:00:00]",
        "[",
        "",
        "2013-06-30 12:33:21",
        "Connecting to example.org, 1",
    ] {
        assert!(!tracker.line(line), "{line}");
    }
    assert!(tracker.line("[Server thread/INFO]: Starting integrated minecraft server version 1"));
    // Another message with the same beginning
    assert!(!tracker.line("2013-06-30 13:05:35 [SERVER] [INFO] Stopping server connection"));
}

#[test]
fn the_log_of_an_earlier_run_is_not_read() {
    let temp = TempDir::new("discord_tail");
    let log = temp.write(
        "logs/latest.log",
        b"[10:00:00] [main/INFO]: one\n[10:00:01] [main/INFO]: two\n",
    );
    let mut tail = LogTail::new(temp.path());
    assert!(tail.read().is_empty());
    // The game moves it away, and the new one soon is longer than it was
    std::fs::rename(&log, temp.join("logs/old.log")).unwrap();
    assert!(tail.read().is_empty());
    let mut file = std::fs::File::create(&log).unwrap();
    write!(file, "[11:00:00] [main/INFO]: ").unwrap();
    assert!(tail.read().is_empty(), "not a whole line");
    write!(file, "three\r\n{}\nhal", "x".repeat(200)).unwrap();
    let lines = tail.read();
    assert_eq!(lines, ["[11:00:00] [main/INFO]: three", &"x".repeat(200)]);
    writeln!(file, "f").unwrap();
    assert_eq!(tail.read(), ["half"]);
    assert!(tail.read().is_empty());
}

#[test]
fn a_log_is_followed_from_its_first_line_and_through_odd_content() {
    let temp = TempDir::new("discord_tail");
    let mut tail = LogTail::new(temp.path());
    assert!(tail.read().is_empty());
    let mut content = b"[11:00:00] [main/INFO]: \xff\xfe\n".to_vec();
    content.extend(vec![b'a'; 3 * 1024 * 1024]);
    content.extend(b"\n[11:00:01] [main/INFO]: end\n");
    let log = temp.write("logs/latest.log", &content);
    assert!(tail.read()[0].starts_with("[11:00:00] [main/INFO]: "));
    let rest: Vec<String> = (0..5).flat_map(|_| tail.read()).collect();
    assert_eq!(rest.last().unwrap(), "[11:00:01] [main/INFO]: end");
    std::fs::remove_file(&log).unwrap();
    std::fs::create_dir(&log).unwrap();
    assert!(tail.read().is_empty());
}

#[test]
fn an_activity_reaches_discord() {
    let place = place();
    let discord = Discord::open(&place, Manner::Answers);
    let presence = Presence::at(1, &place);
    presence.set(Some(Activity::new("Fun", "Singleplayer")));
    assert_eq!(discord.activity()["details"], "Fun");
    let start = Instant::now();
    presence.close(Duration::from_secs(4));
    // The pause between two updates does not count for the end
    assert!(start.elapsed() < Duration::from_secs(3));
    assert!(discord.activity().is_null());
    assert_eq!(discord.next(), Event::Closed);
}

/// A pretended server that says `answer` and waits a little before it leaves.
async fn server(answer: Vec<u8>) -> (ServerAddress, tokio::task::JoinHandle<Vec<u8>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let asked = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let _ = stream.write_all(&answer).await;
        let mut asked = vec![0; 64];
        let length = stream.read(&mut asked).await.unwrap_or(0);
        asked.truncate(length);
        if answer.is_empty() {
            let _ = stream.read(&mut [0]).await;
        }
        asked
    });
    (address.parse().unwrap(), asked)
}

fn number(mut number: u32) -> Vec<u8> {
    let mut out = Vec::new();
    while number >= 0x80 {
        out.push((number & 0x7f) as u8 | 0x80);
        number >>= 7;
    }
    out.push(number as u8);
    out
}

fn status(text: &str) -> Vec<u8> {
    let text = [&number(text.len() as u32), text.as_bytes()].concat();
    [&number(text.len() as u32 + 1), &[0][..], &text].concat()
}

#[tokio::test]
async fn a_server_says_how_many_play() {
    let icon = "a".repeat(100_000);
    let answer = format!(
        r#"{{"version":{{"name":"26.2"}},"favicon":"{icon}","players":{{"online":3,"max":20,"sample":[]}}}}"#
    );
    let (address, asked) = server(status(&answer)).await;
    let players = Players::of(&address).await.unwrap();
    assert_eq!((players.online, players.max), (3, 20));
    let port = address.port.unwrap().to_be_bytes();
    let mut expected = vec![18, 0, 0xff, 0xff, 0xff, 0xff, 0x0f, 9];
    expected.extend(b"127.0.0.1");
    expected.extend(port);
    expected.extend([1, 1, 0]);
    // The length, the number, five bytes of a version, the name with its length
    expected[0] = expected.len() as u8 - 3;
    assert_eq!(asked.await.unwrap(), expected);
}

#[tokio::test]
async fn an_answer_that_makes_no_sense_is_none() {
    let huge = [&number(i32::MAX as u32), &[0][..], &number(i32::MAX as u32)].concat();
    let mut cut = status(r#"{"players":{"online":3,"max":20}}"#);
    cut.truncate(12);
    for answer in [
        huge,
        cut,
        vec![0xff; 64],
        vec![0],
        b"HTTP/1.1 400 Bad Request\r\n\r\n".to_vec(),
        [&[3, 5][..], &[0; 200_000]].concat(),
        status(""),
        status("[]"),
        status("{}"),
        status(r#"{"players":{"online":"3","max":20}}"#),
        status(r#"{"players":{"online":-3,"max":20}}"#),
        status(r#"{"players":{"online":3,"max":4294967296}}"#),
        status(&"[".repeat(100_000)),
    ] {
        let start = Instant::now();
        let (address, _) = server(answer.clone()).await;
        let shown = String::from_utf8_lossy(&answer[..answer.len().min(40)]).into_owned();
        assert_eq!(Players::of(&address).await, None, "{shown}");
        assert!(start.elapsed() < Duration::from_secs(4), "{shown}");
    }
}

#[tokio::test]
async fn a_silent_or_absent_server_is_not_waited_for_long() {
    let (address, _asked) = server(Vec::new()).await;
    let start = Instant::now();
    assert_eq!(Players::of(&address).await, None);
    let waited = start.elapsed();
    assert!((4..8).contains(&waited.as_secs()), "{waited:?}");
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = closed.local_addr().unwrap().to_string();
    drop(closed);
    assert_eq!(Players::of(&address.parse().unwrap()).await, None);
}
