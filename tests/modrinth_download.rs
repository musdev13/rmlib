#![cfg(feature = "modrinth")]

#[path = "common/http.rs"]
mod http;

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use http::{Server, ok, status};
use rmlib::extra::modrinth::{
    ModrinthError, hash, install_mrpack, install_mrpack_without, read_mrpack_files,
    read_mrpack_info,
};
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

fn with_env(mut entry: Value, client: &str) -> Value {
    entry["env"] = json!({"client": client, "server": "required"});
    entry
}

#[test]
fn lists_the_files_of_the_client() {
    let url = |name: &str| format!("https://example.com/{name}");
    let urls = [url("a"), url("mirror")];
    let mut required = entry("mods/a.jar", &urls, b"data");
    required["fileSize"] = json!(4);
    let file = pack(
        json!([
            required,
            with_env(entry("mods/b.jar", &[url("b")], b"b"), "optional"),
            with_env(entry("mods/c.jar", &[url("c")], b"c"), "unsupported"),
        ]),
        "overrides",
        &[("overrides/mods/d.jar", b"d")],
    );

    let files = read_mrpack_files(file.path()).unwrap();

    let paths: Vec<_> = files
        .iter()
        .map(|f| (f.path.as_str(), f.optional))
        .collect();
    assert_eq!(paths, [("mods/a.jar", false), ("mods/b.jar", true)]);
    assert_eq!(files[0].downloads, urls);
    assert_eq!((files[0].size, files[1].size), (Some(4), None));
    assert_eq!(files[0].sha1, hash::sha1_bytes(b"data"));
    assert_eq!(files[0].sha512, Some(hash::sha512_bytes(b"data")));
}

#[tokio::test(flavor = "multi_thread")]
async fn skips_only_optional_files() {
    let server = Server::start(|_, stream| ok(stream, b"data"));
    let mod_file = |name: &str| entry(&format!("mods/{name}.jar"), &[server.url("/")], b"data");
    let file = pack(
        json!([
            mod_file("a"),
            with_env(mod_file("b"), "optional"),
            with_env(mod_file("c"), "optional"),
        ]),
        "overrides",
        &[],
    );
    let dir = tempfile::tempdir().unwrap();
    let install = |skip: &[&str]| {
        let skip: Vec<String> = skip.iter().map(|s| s.to_string()).collect();
        let (file, dir) = (file.path(), dir.path());
        async move { install_mrpack_without(file, dir, &skip, |_, _| {}).await }
    };

    for (skip, message) in [
        (["mods/b.jar", "mods/a.jar"], "not optional: mods/a.jar"),
        (
            ["mods/b.jar", "mods/x.jar"],
            "no such file in the mrpack: mods/x.jar",
        ),
    ] {
        let error = install(&skip).await.unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
    }
    assert_eq!(server.hits(), 0);

    let installed = install(&["mods/b.jar"]).await.unwrap();
    let mods = dir.path().join("mods");
    assert_eq!(installed, [mods.join("a.jar"), mods.join("c.jar")]);
    assert_eq!(server.hits(), 2);
    assert!(!mods.join("b.jar").exists());
}

#[tokio::test]
async fn rejects_an_oversized_manifest() {
    let limit = 8 * 1024 * 1024;
    let packed = |size: usize| {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut zip = zip::ZipWriter::new(file.reopen().unwrap());
        zip.start_file(
            "modrinth.index.json",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        let mut manifest = br#"{"files":[]}"#.to_vec();
        manifest.resize(size, b' ');
        zip.write_all(&manifest).unwrap();
        zip.finish().unwrap();
        file
    };
    let dir = tempfile::tempdir().unwrap();

    let file = packed(limit);
    assert!(read_mrpack_info(file.path()).is_ok());
    assert!(read_mrpack_files(file.path()).unwrap().is_empty());

    let file = packed(limit + 1);
    let errors = [
        read_mrpack_info(file.path()).unwrap_err(),
        read_mrpack_files(file.path()).unwrap_err(),
        install_mrpack(file.path(), dir.path()).await.unwrap_err(),
    ];
    for error in errors {
        assert!(error.to_string().contains("over 8 MiB"), "{error}");
    }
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
