#![cfg(feature = "core")]

mod common;

use std::fs;
use std::io::Write;
use std::path::Path;

use common::{HomeGuard, TempDir, write_file};
use rmlib::core::version::ErrorType;
use rmlib::core::version::install::{
    InstallEvent, InstallOptions, InstallStage, download_client_jar, extract_native_libraries,
    install, install_with, prepare_version_files, resolve_installation_paths,
};

fn native_ext() -> &'static str {
    if cfg!(target_os = "windows") {
        ".dll"
    } else if cfg!(target_os = "macos") {
        ".dylib"
    } else {
        ".so"
    }
}

fn make_jar_with_native(path: &Path, native_name: &str, extra_meta: bool) {
    let file = fs::File::create(path).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();

    if extra_meta {
        writer.start_file("META-INF/MANIFEST.MF", options).unwrap();
        writer.write_all(b"Manifest").unwrap();
    }

    writer.start_file(native_name, options).unwrap();
    writer.write_all(b"native-bytes").unwrap();

    writer.finish().unwrap();
}

#[test]
fn prepare_version_files_creates_dirs_and_writes_json() {
    let dir = TempDir::new("prep_files");
    let versions = dir.join("versions");
    let libs = dir.join("libs");
    let assets = dir.join("assets");
    let body = r#"{"id":"1.20.1","mainClass":"Main"}"#;

    let version_path =
        prepare_version_files(&versions, &libs, &assets, "1.20.1", body, "==========").unwrap();

    assert_eq!(version_path, versions.join("1.20.1"));
    assert!(versions.is_dir());
    assert!(libs.is_dir());
    assert!(assets.is_dir());
    assert!(version_path.is_dir());

    let written = fs::read_to_string(version_path.join("1.20.1.json")).unwrap();
    assert_eq!(written, body);
}

#[test]
fn prepare_version_files_is_idempotent() {
    let dir = TempDir::new("prep_files_idem");
    let versions = dir.join("versions");
    let libs = dir.join("libs");
    let assets = dir.join("assets");

    prepare_version_files(&versions, &libs, &assets, "1.20.1", "{}", "==").unwrap();
    let p2 =
        prepare_version_files(&versions, &libs, &assets, "1.20.1", "{\"new\":1}", "==").unwrap();

    let written = fs::read_to_string(p2.join("1.20.1.json")).unwrap();
    assert_eq!(written, "{\"new\":1}");
}

#[test]
fn resolve_installation_paths_all_some_flags_true() {
    let dir = TempDir::new("rip_some");
    let v = dir.join("v");
    let l = dir.join("l");
    let a = dir.join("a");

    let (cv, cl, ca, versions_path, libs_path, assets_path) =
        resolve_installation_paths(Some(v.clone()), Some(l.clone()), Some(a.clone())).unwrap();

    assert!(cv);
    assert!(cl);
    assert!(ca);
    assert_eq!(versions_path, musutils::fs::expand(&v));
    assert_eq!(libs_path, musutils::fs::expand(&l));
    assert_eq!(assets_path, musutils::fs::expand(&a));
}

#[test]
fn resolve_installation_paths_all_none_flags_false() {
    let home = TempDir::new("rip_none_home");
    let _guard = HomeGuard::new(home.path());

    let (cv, cl, ca, versions_path, libs_path, assets_path) =
        resolve_installation_paths(None, None, None).unwrap();

    assert!(!cv);
    assert!(!cl);
    assert!(!ca);
    assert!(versions_path.is_absolute());
    assert!(libs_path.is_absolute());
    assert!(assets_path.is_absolute());
}

#[test]
fn resolve_installation_paths_mixed_flags() {
    let home = TempDir::new("rip_mixed_home");
    let _guard = HomeGuard::new(home.path());
    let custom = home.join("custom_versions");

    let (cv, cl, ca, _, _, _) = resolve_installation_paths(Some(custom), None, None).unwrap();
    assert!(cv);
    assert!(!cl);
    assert!(!ca);
}

#[test]
fn resolve_installation_paths_broken_config_errors() {
    let home = TempDir::new("rip_broken_home");
    let _guard = HomeGuard::new(home.path());
    let config = musutils::fs::config::config_path("rml", "paths.json");
    assert!(config.starts_with(home.path()), "got: {}", config.display());
    write_file(&config, b"{bad");

    let custom = home.join("custom");
    let err =
        resolve_installation_paths(Some(custom.clone()), Some(custom.clone()), None).unwrap_err();
    assert!(matches!(err, ErrorType::Config(_)), "got: {err}");
    assert!(err.to_string().starts_with("config error: "), "got: {err}");

    resolve_installation_paths(Some(custom.clone()), Some(custom.clone()), Some(custom))
        .expect("the config is not read when every path is given");
}

#[test]
fn extract_native_libraries_extracts_os_specific_file() {
    let dir = TempDir::new("extract_ok");
    let libs = dir.join("libs");
    fs::create_dir_all(&libs).unwrap();

    let jar = libs.join("natives.jar");
    let native_name = format!("libfoo{}", native_ext());
    make_jar_with_native(&jar, &native_name, false);

    extract_native_libraries(&libs);

    let extracted = libs.join("natives").join(&native_name);
    assert!(
        extracted.exists(),
        "expected native {} to be extracted",
        extracted.display()
    );
    assert_eq!(fs::read(&extracted).unwrap(), b"native-bytes");
}

#[test]
fn extract_native_libraries_skips_meta_inf() {
    let dir = TempDir::new("extract_meta");
    let libs = dir.join("libs");
    fs::create_dir_all(&libs).unwrap();

    let jar = libs.join("natives.jar");
    let native_name = format!("libfoo{}", native_ext());
    make_jar_with_native(&jar, &native_name, true);

    extract_native_libraries(&libs);

    let natives = libs.join("natives");
    let manifest = natives.join("MANIFEST.MF");
    assert!(!manifest.exists());
    assert!(natives.join(&native_name).exists());
}

#[test]
fn extract_native_libraries_ignores_non_native_jars() {
    let dir = TempDir::new("extract_no_native");
    let libs = dir.join("libs");
    fs::create_dir_all(&libs).unwrap();

    let jar = libs.join("plain.jar");
    let file = fs::File::create(&jar).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("some/class.class", options).unwrap();
    writer.write_all(b"bytes").unwrap();
    writer.finish().unwrap();

    extract_native_libraries(&libs);

    let natives = libs.join("natives");
    let entries: Vec<_> = fs::read_dir(&natives)
        .map(|rd| rd.filter_map(|e| e.ok()).collect())
        .unwrap_or_default();
    assert!(
        entries.is_empty(),
        "expected no natives, got {:?}",
        entries.len()
    );
}

#[test]
fn extract_native_libraries_empty_dir_ok() {
    let dir = TempDir::new("extract_empty");
    let libs = dir.join("libs");
    fs::create_dir_all(&libs).unwrap();

    extract_native_libraries(&libs);

    assert!(libs.join("natives").is_dir());
}

#[test]
fn prepare_version_files_errors_when_dir_is_a_file() {
    let dir = TempDir::new("prep_files_blocked");
    let versions = dir.write("versions", b"not a dir");
    let libs = dir.join("libs");
    let assets = dir.join("assets");

    let err = prepare_version_files(&versions, &libs, &assets, "1.20.1", "{}", "==").unwrap_err();
    assert!(matches!(err, ErrorType::Io(_)), "got: {err}");
    assert!(
        err.to_string().contains(versions.to_str().unwrap()),
        "got: {err}"
    );
}

#[tokio::test]
async fn download_client_jar_missing_downloads_errors() {
    let dir = TempDir::new("client_jar_missing");
    let json = serde_json::json!({"id": "1.20.1"});

    let err = download_client_jar(&json, dir.path(), "1.20.1", true)
        .await
        .unwrap_err();
    assert!(matches!(err, ErrorType::InvalidData(_)), "got: {err}");
}

#[tokio::test]
async fn install_from_local_json_without_downloads_ok() {
    let dir = TempDir::new("install_local");
    let json_path = dir.write("1.20.1.json", br#"{"id":"1.20.1","mainClass":"Main"}"#);
    let versions = dir.join("versions");

    install(&InstallOptions {
        json_path: Some(json_path),
        versions_path: Some(versions.clone()),
        libs_path: Some(dir.join("libs")),
        assets_path: Some(dir.join("assets")),
        iclient: false,
        ilibs: false,
        iassets: false,
        ijava: false,
        alibs: 1,
        aassets: 1,
        ..InstallOptions::default()
    })
    .await
    .unwrap();

    assert!(versions.join("1.20.1").join("1.20.1.json").is_file());
}

#[tokio::test]
async fn install_with_broken_asset_index_is_incomplete() {
    let dir = TempDir::new("install_broken_index");
    let json_path = dir.write(
        "1.20.1.json",
        br#"{"id":"1.20.1","mainClass":"Main","assetIndex":{"id":"5"}}"#,
    );
    dir.write("assets/indexes/5.json", b"not json");

    let err = install(&InstallOptions {
        json_path: Some(json_path),
        versions_path: Some(dir.join("versions")),
        libs_path: Some(dir.join("libs")),
        assets_path: Some(dir.join("assets")),
        iclient: false,
        ilibs: false,
        iassets: true,
        ijava: false,
        alibs: 1,
        aassets: 1,
        ..InstallOptions::default()
    })
    .await
    .unwrap_err();
    assert!(
        matches!(
            err,
            ErrorType::Incomplete {
                libraries: 0,
                assets: 1
            }
        ),
        "got: {err}"
    );
}

#[tokio::test]
async fn install_without_source_errors() {
    let dir = TempDir::new("install_no_source");

    let err = install(&InstallOptions {
        json_path: None,
        versions_path: Some(dir.join("versions")),
        libs_path: Some(dir.join("libs")),
        assets_path: Some(dir.join("assets")),
        iclient: false,
        ilibs: false,
        iassets: false,
        alibs: 1,
        aassets: 1,
        ..InstallOptions::default()
    })
    .await
    .unwrap_err();
    assert!(matches!(err, ErrorType::NoSource), "got: {err}");
}

// Answers "/ok" with one byte and everything else with 404, `requests` times
fn serve_files(requests: usize) -> String {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().take(requests) {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            reader.read_line(&mut request_line).unwrap();
            let mut header = String::new();
            while reader.read_line(&mut header).unwrap() > 2 {
                header.clear();
            }
            let response: &[u8] = if request_line.starts_with("GET /ok ") {
                b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx"
            } else {
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            };
            stream.write_all(response).unwrap();
        }
    });
    url
}

fn library(name: &str, url: &str, path: &str) -> serde_json::Value {
    serde_json::json!({
        "name": name,
        "downloads": { "artifact": { "url": url, "path": path } }
    })
}

fn local_install(dir: &TempDir, version_json: &serde_json::Value) -> InstallOptions {
    let json_path = dir.write("1.20.1.json", version_json.to_string().as_bytes());
    InstallOptions {
        json_path: Some(json_path),
        versions_path: Some(dir.join("versions")),
        libs_path: Some(dir.join("libs")),
        assets_path: Some(dir.join("assets")),
        iclient: false,
        iassets: false,
        ijava: false,
        alibs: 1,
        ..Default::default()
    }
}

#[test]
fn install_options_default_values() {
    let d = InstallOptions::default();
    assert_eq!(d.version_id, None);
    assert_eq!(d.json_path, None);
    assert!(d.soft && d.iclient && d.ilibs && d.iassets && d.ijava);
    assert_eq!(d.runtime_path, None);
    assert_eq!((d.alibs, d.aassets), (150, 350));
}

#[tokio::test]
async fn install_with_reports_stages_and_library_progress() {
    let dir = TempDir::new("install_events");
    let url = serve_files(2);
    let version_json = serde_json::json!({
        "id": "1.20.1",
        "mainClass": "Main",
        "libraries": [
            library("a:a:1", &format!("{url}/ok"), "a/a.jar"),
            library("b:b:1", &format!("{url}/ok"), "b/b.jar"),
        ]
    });
    let opts = local_install(&dir, &version_json);

    let events = std::sync::Mutex::new(Vec::new());
    install_with(&opts, |e| events.lock().unwrap().push(e))
        .await
        .unwrap();
    let events = events.into_inner().unwrap();

    let stages: Vec<InstallStage> = events
        .iter()
        .filter_map(|e| match e {
            InstallEvent::Stage { stage } => Some(*stage),
            _ => None,
        })
        .collect();
    assert_eq!(
        stages,
        vec![
            InstallStage::Resolve,
            InstallStage::Libraries,
            InstallStage::Natives
        ]
    );

    let progress: Vec<(usize, usize, usize)> = events
        .iter()
        .filter_map(|e| match e {
            InstallEvent::Progress {
                stage: InstallStage::Libraries,
                done,
                total,
                errors,
            } => Some((*done, *total, *errors)),
            _ => None,
        })
        .collect();
    assert_eq!(progress, vec![(1, 2, 0), (2, 2, 0)]);
    assert!(dir.join("libs").join("a").join("a.jar").is_file());
}

#[tokio::test]
async fn install_with_progress_counts_failed_downloads() {
    let dir = TempDir::new("install_events_err");
    let url = serve_files(2);
    let version_json = serde_json::json!({
        "id": "1.20.1",
        "mainClass": "Main",
        "libraries": [
            library("a:a:1", &format!("{url}/ok"), "a/a.jar"),
            library("b:b:1", &format!("{url}/missing"), "b/b.jar"),
        ]
    });
    let opts = local_install(&dir, &version_json);

    let last = std::sync::Mutex::new(None);
    let err = install_with(&opts, |e| {
        if let InstallEvent::Progress { .. } = e {
            *last.lock().unwrap() = Some(e);
        }
    })
    .await
    .unwrap_err();

    assert!(matches!(
        err,
        ErrorType::Incomplete {
            libraries: 1,
            assets: 0
        }
    ));
    assert_eq!(
        last.into_inner().unwrap(),
        Some(InstallEvent::Progress {
            stage: InstallStage::Libraries,
            done: 2,
            total: 2,
            errors: 1
        })
    );
}

#[tokio::test]
async fn install_with_reports_the_java_stage_once() {
    let dir = TempDir::new("install_events_java");
    let version_json = serde_json::json!({
        "id": "1.20.1",
        "mainClass": "Main",
        "javaVersion": { "component": "../java", "majorVersion": 21 }
    });
    let opts = InstallOptions {
        ilibs: false,
        ijava: true,
        runtime_path: Some(dir.join("runtime")),
        ..local_install(&dir, &version_json)
    };
    let events = std::sync::Mutex::new(Vec::new());

    let err = install_with(&opts, |e| events.lock().unwrap().push(e))
        .await
        .unwrap_err();

    assert!(matches!(err, ErrorType::Java(_)), "got: {err}");
    let java = InstallEvent::Stage {
        stage: InstallStage::Java,
    };
    let events = events.into_inner().unwrap();
    assert_eq!(events.iter().filter(|e| **e == java).count(), 1);
}

#[tokio::test]
async fn install_with_error_stops_after_resolve() {
    let dir = TempDir::new("install_events_no_source");
    let opts = InstallOptions {
        versions_path: Some(dir.join("versions")),
        ..Default::default()
    };
    let events = std::sync::Mutex::new(Vec::new());
    let err = install_with(&opts, |e| events.lock().unwrap().push(e))
        .await
        .unwrap_err();
    assert!(matches!(err, ErrorType::NoSource));
    assert_eq!(
        events.into_inner().unwrap(),
        vec![InstallEvent::Stage {
            stage: InstallStage::Resolve
        }]
    );
}

#[test]
fn install_event_serializes_with_type_tag() {
    let stage = serde_json::to_value(InstallEvent::Stage {
        stage: InstallStage::Assets,
    })
    .unwrap();
    assert_eq!(
        stage,
        serde_json::json!({"type": "stage", "stage": "assets"})
    );

    let progress = serde_json::to_value(InstallEvent::Progress {
        stage: InstallStage::Libraries,
        done: 1,
        total: 3,
        errors: 0,
    })
    .unwrap();
    assert_eq!(
        progress,
        serde_json::json!({"type": "progress", "stage": "libraries", "done": 1, "total": 3, "errors": 0})
    );
}

#[tokio::test]
async fn rejects_invalid_assets_and_unsafe_ids() {
    use rmlib::core::version::install::process_assets;
    let tmp = TempDir::new("validate_meta");
    let root = tmp.path();
    assert!(prepare_version_files(root, root, root, "../escape", "{}", "").is_err());
    fs::create_dir_all(root.join("indexes")).unwrap();
    for (name, hash) in [
        ("ok", "€"),
        ("../escape", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
    ] {
        fs::write(
            root.join("indexes/legacy.json"),
            serde_json::json!({"objects":{(name):{"hash":hash}}}).to_string(),
        )
        .unwrap();
        assert!(
            process_assets(&serde_json::json!({}), root, 1, true)
                .await
                .is_err()
        );
    }
}
#[tokio::test]
async fn only_legacy_assets_are_copied_by_name() {
    use rmlib::core::version::install::process_assets;
    let hash = "a9993e364706816aba3e25717850c26c9cd0d89d";
    for (index, copied) in [("legacy", true), ("pre-1.6", false), ("1.7.4", false)] {
        let tmp = TempDir::new("named_assets");
        let root = tmp.path();
        write_file(&root.join(format!("objects/a9/{hash}")), b"abc");
        write_file(
            &root.join(format!("indexes/{index}.json")),
            serde_json::json!({"objects":{"icons/a.png":{"hash":hash}}})
                .to_string()
                .as_bytes(),
        );
        let version = serde_json::json!({"assets":index,"assetIndex":{"id":index}});

        process_assets(&version, root, 1, true).await.unwrap();

        let named = root.join("virtual/legacy/icons/a.png");
        assert_eq!(named.is_file(), copied, "{index}");
    }
}
#[cfg(target_os = "linux")]
#[test]
fn extracts_only_selected_natives() {
    use rmlib::core::version::install::extract_version_natives;
    let tmp = TempDir::new("version_native");
    let root = tmp.path();
    make_jar_with_native(&root.join("native.jar"), "libx.so.1", false);
    let mut json = serde_json::json!({"libraries":[{"name":"x:y:1.64.0:natives-linux","downloads":{"artifact":{"path":"native.jar"}}}]});
    extract_version_natives(&json, root, "v1").unwrap();
    assert!(root.join("natives/v1/libx.so.1").exists());
    json["libraries"][0]["extract"] = serde_json::json!({"exclude":["libx"]});
    extract_version_natives(&json, root, "v2").unwrap();
    assert!(!root.join("natives/v2/libx.so.1").exists());
}

#[tokio::test]
async fn legacy_assets_are_copied_only_when_changed() {
    use rmlib::core::version::install::process_assets;
    let tmp = TempDir::new("legacy_copies");
    let root = tmp.path();
    let hash = "a9993e364706816aba3e25717850c26c9cd0d89d";
    write_file(&root.join(format!("objects/a9/{hash}")), b"abc");
    let index = serde_json::json!({"objects":{"a.png":{"hash":hash},"b.png":{"hash":hash}}});
    write_file(
        &root.join("indexes/legacy.json"),
        index.to_string().as_bytes(),
    );
    let version = serde_json::json!({"assets":"legacy"});
    let [kept, changed] = ["a.png", "b.png"].map(|name| root.join("virtual/legacy").join(name));
    process_assets(&version, root, 1, true).await.unwrap();
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    let file = fs::File::options().write(true).open(&kept).unwrap();
    file.set_modified(old).unwrap();
    drop(file);
    fs::write(&changed, "xyz").unwrap();

    process_assets(&version, root, 1, true).await.unwrap();

    assert_eq!(fs::metadata(&kept).unwrap().modified().unwrap(), old);
    assert_eq!(fs::read(&changed).unwrap(), b"abc");
}
