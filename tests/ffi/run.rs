use super::helpers::*;
use rmlib::ffi::exports::*;
use std::ffi::CString;
use std::fs;

use crate::common::{HomeGuard, TempDir};

fn options(dir: &TempDir, extra: serde_json::Value) -> CString {
    let version_dir = dir.join("versions").join("1.20.1");
    fs::create_dir_all(&version_dir).unwrap();
    let version_json = serde_json::json!({
        "id": "1.20.1",
        "mainClass": "net.minecraft.client.main.Main",
        "assetIndex": { "id": "5" },
        "libraries": [],
        "arguments": { "jvm": [], "game": ["--username", "${auth_player_name}"] }
    });
    fs::write(
        version_dir.join("1.20.1.json"),
        serde_json::to_vec(&version_json).unwrap(),
    )
    .unwrap();

    let mut opts = serde_json::json!({
        "version_id": "1.20.1",
        "username": "Steve",
        "ram_count": "1G",
        "versions_path": dir.join("versions"),
        "assets_path": dir.join("assets"),
        "libs_path": dir.join("libs"),
        "native_path": dir.join("natives"),
        "game_path": dir.join("game"),
    });
    for (k, v) in extra.as_object().unwrap() {
        opts[k] = v.clone();
    }
    CString::new(opts.to_string()).unwrap()
}

#[test]
fn ffi_build_argv_returns_array() {
    let dir = TempDir::new("ffi_build_argv");
    let opts = options(&dir, serde_json::json!({}));

    let s = unsafe { take_string(rmlib_build_argv(opts.as_ptr())) }.unwrap();
    let argv: Vec<String> = serde_json::from_str(&s).unwrap();
    assert_eq!(argv[0], "java");
    assert!(argv.contains(&"-Xmx1G".to_string()));
    assert!(argv.contains(&"Steve".to_string()));
}

#[test]
fn ffi_build_argv_uses_java_path() {
    let dir = TempDir::new("ffi_build_argv_java");
    let opts = options(
        &dir,
        serde_json::json!({ "java_path": "/opt/jdk/bin/java" }),
    );

    let s = unsafe { take_string(rmlib_build_argv(opts.as_ptr())) }.unwrap();
    let argv: Vec<String> = serde_json::from_str(&s).unwrap();
    assert_eq!(argv[0], "/opt/jdk/bin/java");
}

#[test]
fn ffi_build_command_returns_string() {
    let dir = TempDir::new("ffi_build_command");
    let opts = options(&dir, serde_json::json!({}));

    let s = unsafe { take_string(rmlib_build_command(opts.as_ptr())) }.unwrap();
    assert!(s.starts_with("java "), "got: {s}");
    assert!(s.contains("net.minecraft.client.main.Main"));
}

#[test]
fn ffi_build_argv_missing_username_errors() {
    let dir = TempDir::new("ffi_build_argv_nouser");
    let opts = options(&dir, serde_json::json!({ "username": null }));

    unsafe { clear_error() };
    let ptr = unsafe { rmlib_build_argv(opts.as_ptr()) };
    assert!(ptr.is_null());
    let err = unsafe { take_error() }.expect("expected error");
    assert!(err.contains("missing username"), "got: {err}");
}

#[test]
fn ffi_run_client_without_version_json_errors() {
    let dir = TempDir::new("ffi_run_client_missing");
    let opts = options(&dir, serde_json::json!({ "version_id": "9.9.9" }));

    unsafe { clear_error() };
    assert_eq!(unsafe { rmlib_run_client(opts.as_ptr()) }, -1);
    let err = unsafe { take_error() }.expect("expected error");
    assert!(err.contains("client json not found"), "got: {err}");
}

// `hostname` stands in for java, as in `game.rs`
#[test]
fn ffi_run_client_does_not_return_the_code_of_the_game() {
    let dir = TempDir::new("ffi_run_client_code");
    fs::create_dir_all(dir.join("game")).unwrap();
    let opts = options(&dir, serde_json::json!({ "java_path": "hostname" }));
    let log = dir.join("game.log");
    let log_path = CString::new(log.to_string_lossy().as_bytes()).unwrap();

    assert_eq!(unsafe { rmlib_run_client(opts.as_ptr()) }, 0);
    let to_log = unsafe { rmlib_run_client_to_log(opts.as_ptr(), log_path.as_ptr()) };
    assert_eq!(to_log, 0);
    assert!(!fs::read(log).unwrap().is_empty());
}

#[test]
fn ffi_run_client_to_log_rejects_missing_version_json() {
    let dir = TempDir::new("ffi_run_client_to_log_missing");
    let opts = options(&dir, serde_json::json!({ "version_id": "9.9.9" }));
    let log = CString::new(dir.join("logs/game.log").to_string_lossy().as_bytes()).unwrap();

    unsafe { clear_error() };
    assert_eq!(
        unsafe { rmlib_run_client_to_log(opts.as_ptr(), log.as_ptr()) },
        -1
    );
    let err = unsafe { take_error() }.expect("expected error");
    assert!(err.contains("client json not found"), "got: {err}");
}

#[test]
fn ffi_build_argv_works_without_game_path() {
    let dir = TempDir::new("ffi_build_argv_game_path");
    for game_path in [serde_json::Value::Null, serde_json::json!("")] {
        let opts = options(&dir, serde_json::json!({ "game_path": game_path }));
        let argv = unsafe { take_string(rmlib_build_argv(opts.as_ptr())) }.unwrap();
        assert!(argv.contains("Steve"), "got: {argv}");
    }
}

#[test]
fn ffi_build_argv_expands_tilde_in_java_path() {
    let home = TempDir::new("ffi_build_argv_java_tilde");
    let _guard = HomeGuard::new(home.path());
    for (java_path, expected) in [
        ("~/jdk/bin/java", home.join("jdk").join("bin").join("java")),
        ("java21", "java21".into()),
    ] {
        let opts = options(&home, serde_json::json!({ "java_path": java_path }));
        let s = unsafe { take_string(rmlib_build_argv(opts.as_ptr())) }.unwrap();
        let argv: Vec<String> = serde_json::from_str(&s).unwrap();
        assert_eq!(std::path::Path::new(&argv[0]), expected);
    }
}

#[test]
fn ffi_build_argv_uses_the_quilt_profile() {
    let dir = TempDir::new("ffi_build_argv_quilt");
    let opts = options(&dir, serde_json::json!({ "quilt_version": "0.26.4" }));
    dir.write(
        "versions/modloaders/quilt/1.20.1/0.26.4.json",
        br#"{"mainClass":"org.quiltmc.loader.impl.launch.knot.KnotClient","libraries":[]}"#,
    );
    let s = unsafe { take_string(rmlib_build_argv(opts.as_ptr())) }.unwrap();
    assert!(s.contains("org.quiltmc.loader.impl.launch.knot.KnotClient"));
}
