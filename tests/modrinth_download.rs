#![cfg(feature = "modrinth")]

#[path = "common/http.rs"]
mod http;

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use http::{Server, ok, status};
use rmlib::extra::modrinth::{ModrinthError, hash, install_mrpack};
use serde_json::{Value, json};

fn pack(files: Value, overrides: &str, entries: &[(&str, &[u8])]) -> tempfile::NamedTempFile {
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut zip = zip::ZipWriter::new(file.reopen().unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("modrinth.index.json", options).unwrap();
    let manifest = json!({"files": files, "overrides": overrides}).to_string();
    zip.write_all(manifest.as_bytes()).unwrap();
    for (name, data) in entries {
        zip.start_file(*name, options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
    file
}

fn entry(path: &str, urls: &[String], data: &[u8]) -> Value {
    json!({
        "path": path,
        "downloads": urls,
        "hashes": {"sha1": hash::sha1_bytes(data), "sha512": hash::sha512_bytes(data)},
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn downloads_concurrently_with_a_bound_and_keeps_manifest_order() {
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let (now, max) = (Arc::clone(&active), Arc::clone(&peak));
    let server = Server::route(move |_, path, stream| {
        let current = now.fetch_add(1, Ordering::SeqCst) + 1;
        max.fetch_max(current, Ordering::SeqCst);
        // Earlier files finish later
        let number: u64 = path.trim_start_matches('/').parse().unwrap();
        std::thread::sleep(Duration::from_millis(100 + (24 - number) * 5));
        now.fetch_sub(1, Ordering::SeqCst);
        ok(stream, path.as_bytes());
    });
    let files: Vec<Value> = (0..24)
        .map(|i| {
            let path = format!("/{i}");
            entry(
                &format!("mods/{i}.jar"),
                &[server.url(&path)],
                path.as_bytes(),
            )
        })
        .collect();
    let file = pack(
        json!(files),
        "overrides",
        &[("overrides/config/a.txt", b"a")],
    );
    let dir = tempfile::tempdir().unwrap();

    let installed = install_mrpack(file.path(), dir.path()).await.unwrap();

    let mut expected: Vec<_> = (0..24)
        .map(|i| dir.path().join(format!("mods/{i}.jar")))
        .collect();
    expected.push(dir.path().join("config/a.txt"));
    assert_eq!(installed, expected);
    assert_eq!(std::fs::read(&installed[3]).unwrap(), b"/3");
    let peak = peak.load(Ordering::SeqCst);
    assert!((2..=8).contains(&peak), "peak concurrency {peak}");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let plain = dir.path().join("plain");
        std::fs::write(&plain, b"").unwrap();
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode();
        assert_eq!(mode(&installed[0]), mode(&plain));
        assert_eq!(mode(&installed[24]), mode(&plain));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn falls_back_to_other_urls_and_retries() {
    let broken = Server::start(|_, stream| status(stream, 404));
    let flaky = Server::start(|n, stream| {
        if n == 0 {
            status(stream, 500);
        } else {
            ok(stream, b"data");
        }
    });
    let files = json!([entry(
        "mods/a.jar",
        &[broken.url("/a"), flaky.url("/a")],
        b"data"
    )]);
    let file = pack(files, "overrides", &[]);
    let dir = tempfile::tempdir().unwrap();

    install_mrpack(file.path(), dir.path()).await.unwrap();

    assert_eq!(
        std::fs::read(dir.path().join("mods/a.jar")).unwrap(),
        b"data"
    );
    assert_eq!((broken.hits(), flaky.hits()), (1, 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn validates_everything_before_downloading() {
    let server = Server::start(|_, stream| ok(stream, b"data"));
    let good = entry("mods/a.jar", &[server.url("/a")], b"data");
    let unsafe_path = entry("../escape", &[server.url("/b")], b"data");
    let mut no_sha1 = entry("mods/b.jar", &[server.url("/b")], b"data");
    no_sha1["hashes"] = json!({});
    let no_url = entry("mods/b.jar", &[], b"data");
    let packs = [
        pack(json!([good.clone(), unsafe_path]), "overrides", &[]),
        pack(json!([good.clone(), no_sha1]), "overrides", &[]),
        pack(json!([good.clone(), no_url]), "overrides", &[]),
        pack(json!([good]), "../overrides", &[]),
    ];
    let dir = tempfile::tempdir().unwrap();
    for file in packs {
        assert!(install_mrpack(file.path(), dir.path()).await.is_err());
    }
    assert_eq!(server.hits(), 0);
    assert!(!dir.path().join("mods/a.jar").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_duplicate_paths_before_downloading() {
    let server = Server::start(|_, stream| ok(stream, b"data"));
    let dir = tempfile::tempdir().unwrap();
    for second in ["mods/a.jar", "Mods/A.JAR", "mods//a.jar", "mods/./a.jar"] {
        let files = json!([
            entry("mods/a.jar", &[server.url("/a")], b"data"),
            entry(second, &[server.url("/b")], b"data"),
        ]);
        let file = pack(files, "overrides", &[]);
        let error = install_mrpack(file.path(), dir.path()).await.unwrap_err();
        assert!(
            error.to_string().contains("duplicate mrpack path"),
            "{second}: {error}"
        );
    }
    assert_eq!(server.hits(), 0);
    assert!(!dir.path().join("mods").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn hash_mismatch_keeps_the_existing_file_and_leaves_no_temporaries() {
    let server = Server::start(|_, stream| ok(stream, b"tampered"));
    let files = json!([entry("mods/a.jar", &[server.url("/a")], b"data")]);
    let file = pack(files, "overrides", &[("overrides/x.txt", b"x")]);
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("mods")).unwrap();
    std::fs::write(dir.path().join("mods/a.jar"), b"old").unwrap();

    let error = install_mrpack(file.path(), dir.path()).await.unwrap_err();

    assert!(matches!(error, ModrinthError::HashMismatch { .. }));
    assert_eq!(
        std::fs::read(dir.path().join("mods/a.jar")).unwrap(),
        b"old"
    );
    assert_eq!(
        std::fs::read_dir(dir.path().join("mods")).unwrap().count(),
        1
    );
    assert!(!dir.path().join("x.txt").exists());
}

#[test]
fn install_future_is_send() {
    fn send<T: Send>(_: T) {}
    send(install_mrpack(
        std::path::Path::new("a"),
        std::path::Path::new("b"),
    ));
}

// Takes over 30 seconds: the former total timeout cut such downloads off
#[tokio::test(flavor = "multi_thread")]
async fn download_longer_than_thirty_seconds_completes() {
    let server = Server::start(|_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 32\r\n\r\n");
        for _ in 0..32 {
            std::thread::sleep(Duration::from_secs(1));
            let _ = stream.write_all(b"x");
        }
    });
    let files = json!([entry("mods/a.jar", &[server.url("/a")], &[b'x'; 32])]);
    let file = pack(files, "overrides", &[]);
    let dir = tempfile::tempdir().unwrap();

    install_mrpack(file.path(), dir.path()).await.unwrap();

    assert_eq!(server.hits(), 1);
}
