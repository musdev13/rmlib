//! `run_client` between the game and the terminal. This executable also plays the
//! launcher and the game, in processes of their own: what they print is what is tested.
#![cfg(feature = "core")]

mod common;

use std::io::{Read, Write, stderr, stdin, stdout};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::TempDir;
use rmlib::core::run::{LaunchExtras, LaunchOptions, run_client_to_log_with, run_client_with};

/// What the game does. Set in the launcher and the game, never in the tests.
const GAME: &str = "RMLIB_TEST_GAME";
const DIR: &str = "RMLIB_TEST_DIR";
const VERSION: &[u8] = br#"{"id": "1.0", "mainClass": "Main", "libraries": []}"#;
/// Sets the title and the color, clears the screen, turns the text around.
const EVIL: &str = "\u{1b}]0;title\u{7}\u{1b}[31m\u{1b}[2J\u{202e}evil\u{9b}0m\u{8}\r";

fn play(role: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", role, "--nocapture", "--"]);
    command
}

fn launch(dir: &TempDir, game: &str) -> Child {
    dir.write("versions/1.0/1.0.json", VERSION);
    play("the_launcher")
        .env(GAME, game)
        .env(DIR, dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

fn exit_code(launcher: &mut Child) -> Option<i32> {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(15) {
        if let Some(status) = launcher.try_wait().unwrap() {
            return status.code();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = launcher.kill();
    panic!("the launcher does not end");
}

fn read_until(out: &mut impl Read, text: &[u8]) {
    let mut seen = Vec::new();
    while !seen.ends_with(text) {
        let mut byte = [0];
        let read = out.read(&mut byte).unwrap();
        assert_eq!(read, 1, "{:?}", String::from_utf8_lossy(&seen));
        seen.push(byte[0]);
    }
}

fn settings(dir: &str) -> (LaunchOptions, LaunchExtras) {
    let evil = || EVIL.to_string();
    let opts = LaunchOptions {
        version_id: "1.0".into(),
        ram_count: evil(),
        username: evil(),
        profile_name: Some(evil()),
        uuid: evil(),
        xuid: evil(),
        token: evil(),
        versions_path: format!("{dir}/versions"),
        assets_path: format!("{dir}/assets"),
        libs_path: format!("{dir}/libs"),
        game_path: dir.into(),
        java_path: Some(evil()),
        custom_jvm_args: vec![evil()],
        custom_game_args: vec![evil()],
        ..Default::default()
    };
    let mut extras = LaunchExtras::default();
    // The wrapper is the game, and does not start the Java it is given
    let game = play("the_game");
    let words = std::iter::once(game.get_program()).chain(game.get_args());
    extras.wrapper = Some(words.map(|word| word.to_str().unwrap().into()).collect());
    (opts, extras)
}

#[test]
fn the_launcher() {
    let (Ok(_), Ok(dir)) = (std::env::var(GAME), std::env::var(DIR)) else {
        return;
    };
    let (opts, extras) = settings(&dir);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let status = runtime.block_on(run_client_with(&opts, &extras)).unwrap();
    // Must not wait for the output either
    drop(runtime);
    std::process::exit(status.code().unwrap());
}

#[test]
// The process it leaves must outlive it
#[allow(clippy::zombie_processes)]
fn the_game() {
    let (Ok(game), Ok(dir)) = (std::env::var(GAME), std::env::var(DIR)) else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    // Ends a test that would wait for ever
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(20));
        std::process::exit(8);
    });
    match game.as_str() {
        "ends" => {}
        "prints" => {
            write!(stdout(), "out {EVIL}\nПривет").unwrap();
            write!(stderr(), "err {EVIL}\nlast").unwrap();
        }
        "asks" => {
            print!("Name? ");
            stdout().flush().unwrap();
            let mut name = String::new();
            stdin().read_line(&mut name).unwrap();
            println!("Hello {name}");
        }
        "floods" => {
            for _ in 0..20_000 {
                let _ = writeln!(stdout(), "a line that nobody reads any more");
                let _ = writeln!(stderr(), "a line that nobody reads any more");
            }
            std::fs::write(dir.join("done"), "").unwrap();
        }
        "leaves a child" => {
            // Not in the directory of the test, which could not be deleted
            let mut child = play("the_game");
            child.env(GAME, "holds").current_dir(std::env::temp_dir());
            child.spawn().unwrap();
            println!("last line");
        }
        "holds" => {
            while dir.join("versions").is_dir() {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        _ => unreachable!(),
    }
    std::process::exit(7);
}

fn assert_harmless(text: &str) {
    let bad = |c: char| (c.is_control() && !matches!(c, '\n' | '\r')) || c == '\u{202e}';
    // Statuses are colored
    let rest = text.replace("\u{1b}[", "");
    assert!(!rest.contains(bad), "{text:?}");
    assert!(!text.contains("\u{1b}[2J"), "{text:?}");
    assert!(!text.contains("title"), "{text:?}");
}

#[test]
fn settings_cannot_control_the_terminal() {
    let dir = TempDir::new("terminal_settings");
    let output = launch(&dir, "ends").wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(7));
    let printed = String::from_utf8(output.stderr).unwrap();
    assert_harmless(&printed);
    for name in [
        "player",
        "profile",
        "UUID",
        "XUID",
        "RAM",
        "Java executable",
        "custom JVM arguments",
        "custom game arguments",
    ] {
        assert!(printed.contains(&format!("{name}: evil\n")), "{printed:?}");
    }
}

#[test]
fn output_cannot_control_the_terminal() {
    let dir = TempDir::new("terminal_output");
    let output = launch(&dir, "prints").wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(7));
    let out = String::from_utf8(output.stdout).unwrap();
    let err = String::from_utf8(output.stderr).unwrap();
    assert_harmless(&out);
    assert_harmless(&err);
    assert!(out.contains("out evil\nПривет"), "{out:?}");
    assert!(err.contains("err evil\nlast"), "{err:?}");
}

#[test]
fn a_question_is_shown_and_answered() {
    let dir = TempDir::new("terminal_asks");
    let mut launcher = launch(&dir, "asks");
    let mut out = launcher.stdout.take().unwrap();
    read_until(&mut out, b"Name? ");
    launcher
        .stdin
        .take()
        .unwrap()
        .write_all(b"Steve\n")
        .unwrap();
    let mut rest = String::new();
    out.read_to_string(&mut rest).unwrap();
    assert!(rest.starts_with("Hello Steve\n"), "{rest:?}");
    assert_eq!(exit_code(&mut launcher), Some(7));
}

#[test]
fn a_closed_terminal_does_not_stop_the_game() {
    let dir = TempDir::new("terminal_closed");
    let mut launcher = launch(&dir, "floods");
    read_until(launcher.stdout.as_mut().unwrap(), b"reads");
    drop(launcher.stdout.take());
    drop(launcher.stderr.take());
    assert_eq!(exit_code(&mut launcher), Some(7));
    assert!(dir.join("done").is_file());
}

#[test]
fn a_process_left_by_the_game_is_not_waited_for() {
    let dir = TempDir::new("terminal_child");
    let mut launcher = launch(&dir, "leaves a child");
    assert_eq!(exit_code(&mut launcher), Some(7));
    read_until(launcher.stdout.as_mut().unwrap(), b"last line\n");
}

#[tokio::test]
async fn a_log_file_gets_the_output_as_it_is() {
    let dir = TempDir::new("terminal_log");
    dir.write("versions/1.0/1.0.json", VERSION);
    let path = dir.path().to_str().unwrap();
    let (opts, mut extras) = settings(path);
    extras.env = vec![(GAME.into(), "prints".into()), (DIR.into(), path.into())];
    let log = dir.join("game.log");

    let status = run_client_to_log_with(&opts, &extras, &log).await.unwrap();

    assert_eq!(status.code(), Some(7));
    let text = std::fs::read_to_string(log).unwrap();
    let evil = EVIL.trim_end();
    assert!(text.contains(&format!("[stdout] out {evil}\n")), "{text:?}");
    assert!(text.contains(&format!("[stderr] err {evil}\n")), "{text:?}");
}
