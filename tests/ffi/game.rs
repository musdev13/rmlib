use super::helpers::*;
use rmlib::ffi::exports::*;
use std::ffi::CString;
use std::fs;

use crate::common::TempDir;

// `hostname` stands in for java: it exists everywhere, rejects the JVM flags
// with a message and exits with a non-zero code
fn options(dir: &TempDir, java_path: &str) -> CString {
    let version_dir = dir.join("versions").join("1.20.1");
    fs::create_dir_all(&version_dir).unwrap();
    let version_json = serde_json::json!({
        "id": "1.20.1",
        "mainClass": "net.minecraft.client.main.Main",
        "libraries": [],
        "arguments": { "jvm": [], "game": [] }
    });
    fs::write(
        version_dir.join("1.20.1.json"),
        serde_json::to_vec(&version_json).unwrap(),
    )
    .unwrap();

    let opts = serde_json::json!({
        "version_id": "1.20.1",
        "username": "Steve",
        "versions_path": dir.join("versions"),
        "assets_path": dir.join("assets"),
        "libs_path": dir.join("libs"),
        "game_path": dir.path(),
        "spawn_path": dir.path(),
        "java_path": java_path,
        "capture_output": true,
    });
    CString::new(opts.to_string()).unwrap()
}

#[test]
fn ffi_game_captures_output_and_exit_code() {
    let dir = TempDir::new("ffi_game_run");
    let opts = options(&dir, "hostname");

    let game = unsafe { rmlib_spawn_client(opts.as_ptr()) };
    assert!(!game.is_null(), "spawn failed: {:?}", unsafe {
        take_error()
    });
    assert!(unsafe { rmlib_game_pid(game) } > 0);

    let mut lines = Vec::new();
    while let Some(line) = unsafe { take_string(rmlib_game_next_line(game)) } {
        let line: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert!(line["stream"] == "stdout" || line["stream"] == "stderr");
        lines.push(line);
    }
    assert!(!lines.is_empty());

    let mut code = 0;
    assert_eq!(unsafe { rmlib_game_wait(game, &mut code) }, 0);
    assert_ne!(code, 0);
    unsafe { rmlib_game_free(game) };
}

#[test]
fn ffi_spawn_client_missing_program_errors() {
    let dir = TempDir::new("ffi_game_missing");
    let opts = options(&dir, "rmlib-no-such-java");

    unsafe { clear_error() };
    let game = unsafe { rmlib_spawn_client(opts.as_ptr()) };
    assert!(game.is_null());
    let err = unsafe { take_error() }.expect("expected error");
    assert!(err.contains("failed to execute java process"), "got: {err}");
}

#[test]
fn ffi_game_null_handle() {
    unsafe { clear_error() };
    assert_eq!(unsafe { rmlib_game_pid(std::ptr::null()) }, -1);
    assert!(unsafe { rmlib_game_next_line(std::ptr::null()) }.is_null());
    assert_eq!(
        unsafe { take_error() }.as_deref(),
        Some("game handle is null")
    );
    assert_eq!(unsafe { rmlib_game_kill(std::ptr::null()) }, -1);
    assert_eq!(
        unsafe { rmlib_game_wait(std::ptr::null(), std::ptr::null_mut()) },
        -1
    );
    assert_eq!(
        unsafe { rmlib_game_try_wait(std::ptr::null(), std::ptr::null_mut()) },
        -1
    );
    unsafe { rmlib_game_free(std::ptr::null_mut()) };
}

#[test]
fn ffi_game_try_wait_reports_exit() {
    let dir = TempDir::new("ffi_game_try_wait");
    let opts = options(&dir, "hostname");
    let game = unsafe { rmlib_spawn_client(opts.as_ptr()) };
    assert!(!game.is_null(), "spawn failed: {:?}", unsafe {
        take_error()
    });

    let started = std::time::Instant::now();
    let mut code = 0;
    let result = loop {
        match unsafe { rmlib_game_try_wait(game, &mut code) } {
            0 if started.elapsed().as_secs() < 30 => {
                assert_eq!(code, 0, "exit_code is written only after the exit");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            result => break result,
        }
    };
    assert_eq!(result, 1);
    assert_ne!(code, 0);
    unsafe { rmlib_game_free(game) };
}
