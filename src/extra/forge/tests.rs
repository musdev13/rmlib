use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use sha1::{Digest, Sha1};

use super::install::install_loader;
use crate::core::download::test_server::{Server, ok, status};
use crate::core::version::ErrorType;
use crate::extra::forge_meta::installer_url;
use crate::extra::installer::InstallerOutput;

const LIST: &str = "<metadata><versioning><versions>\
    <version>1.7.10-10.13.4.1614-1.7.10</version><version>1.12.2-14.23.5.2864</version>\
    <version>1.14.4-28.1.15</version><version>1.20.1-47.4.32</version>\
    </versions></versioning></metadata>";

fn sha1(bytes: &[u8]) -> String {
    let digest = Sha1::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in entries {
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(*name, options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// `java -cp <classpath> <main class> <from> <to>`: copies a file, or fails.
fn java(dir: &Path) -> PathBuf {
    let (name, script) = if cfg!(windows) {
        let script = "@echo off\r\nif \"%~3\"==\"test.Fail\" (echo bad input& exit /b 3)\r\n\
            if not \"%~3\"==\"test.Copy\" exit /b 0\r\nset \"from=%~4\"\r\nset \"to=%~5\"\r\n\
            set \"to=%to:/=\\%\"\r\nfor %%d in (\"%to%\") do mkdir \"%%~dpd\" 2>nul\r\n\
            copy /b \"%from:/=\\%\" \"%to%\" >nul\r\n";
        ("java.cmd", script)
    } else {
        let script = "#!/bin/sh\n[ \"$3\" = test.Fail ] && echo bad input && exit 3\n\
            [ \"$3\" = test.Copy ] || exit 0\nmkdir -p \"$(dirname \"$5\")\" && cp \"$4\" \"$5\"\n";
        ("java", script)
    };
    let path = dir.join(name);
    std::fs::write(&path, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

struct Site {
    temp: tempfile::TempDir,
    server: Server,
    installer: Arc<Mutex<Vec<u8>>>,
    libraries: Arc<AtomicBool>,
    game: String,
    forge: String,
}

impl Site {
    fn new(game: &str, forge: &str) -> Self {
        let installer = Arc::new(Mutex::new(Vec::new()));
        let libraries = Arc::new(AtomicBool::new(true));
        let (body, up) = (Arc::clone(&installer), Arc::clone(&libraries));
        let server = Server::route(move |_, path, stream| {
            let body = body.lock().unwrap().clone();
            match path {
                path if path.ends_with("maven-metadata.xml") => ok(stream, LIST.as_bytes()),
                path if path.ends_with("-installer.jar") && !body.is_empty() => ok(stream, &body),
                path if path.ends_with("-installer.jar.sha1") && !body.is_empty() => {
                    ok(stream, sha1(&body).as_bytes())
                }
                path if path.starts_with("/libs/") && up.load(Ordering::SeqCst) => {
                    ok(stream, path.as_bytes())
                }
                _ => status(stream, 404),
            }
        });
        // Java 8 has trouble with such paths
        let temp = tempfile::Builder::new().prefix("a \u{444} ").tempdir();
        let site = Self {
            temp: temp.unwrap(),
            server,
            installer,
            libraries,
            game: game.into(),
            forge: forge.into(),
        };
        let dir = site.versions().join(game);
        std::fs::create_dir_all(&dir).unwrap();
        let version = json!({"id": game, "libraries": [{"name": "com.mojang:game:1"}]});
        std::fs::write(dir.join(format!("{game}.json")), version.to_string()).unwrap();
        std::fs::write(dir.join(format!("{game}.jar")), b"the game").unwrap();
        java(site.temp.path());
        site
    }

    fn serve(&self, entries: &[(&str, &[u8])]) {
        *self.installer.lock().unwrap() = zip(entries);
    }

    fn versions(&self) -> PathBuf {
        self.temp.path().join("versions")
    }

    fn library(&self, path: &str) -> PathBuf {
        self.temp.path().join("libs/modloaders/forge").join(path)
    }

    fn profile(&self) -> Option<Value> {
        let dir = self.versions().join("modloaders/forge").join(&self.game);
        let bytes = std::fs::read(dir.join(format!("{}.json", self.forge))).ok()?;
        Some(serde_json::from_slice(&bytes).unwrap())
    }

    async fn install(&self) -> Result<(), ErrorType> {
        let name = if cfg!(windows) { "java.cmd" } else { "java" };
        let result = install_loader(
            &self.versions(),
            &self.temp.path().join("libs"),
            &self.game,
            &self.forge,
            &self.temp.path().join(name),
            &self.server.url(""),
            InstallerOutput::Silent,
        )
        .await;
        let dir = self.versions().join("modloaders/forge");
        let left = std::fs::read_dir(dir).into_iter().flatten().flatten();
        let left: Vec<_> = left.map(|entry| entry.file_name()).collect();
        assert!(left.iter().all(|name| *name == *self.game), "{left:?}");
        result
    }

    async fn refused(&self) -> String {
        let error = self.install().await.unwrap_err().to_string();
        assert!(self.profile().is_none(), "{error}");
        error
    }

    fn library_entry(&self, name: &str, path: &str, sha1: Option<&str>) -> Value {
        json!({"name": name, "downloads": {"artifact": {
            "path": path, "url": self.server.url(&format!("/libs/{path}")), "sha1": sha1,
        }}})
    }
}

fn old_profile(site: &Site) -> Value {
    json!({
        "install": {
            "path": "net.minecraftforge:forge:1.7.10-10.13.4.1614-1.7.10",
            "filePath": "forge-universal.jar",
        },
        "versionInfo": {
            "id": "1.7.10-Forge",
            "mainClass": "net.minecraft.launchwrapper.Launch",
            "minecraftArguments": "--username ${auth_player_name} --tweakClass x",
            "libraries": [
                {"name": "net.minecraftforge:forge:1.7.10-10.13.4.1614-1.7.10",
                 "url": "http://maven.minecraftforge.net/"},
                {"name": "a:b:1", "url": site.server.url("/libs/"),
                 "checksums": [sha1(b"/libs/a/b/1/b-1.jar"), "of the packed file"]},
                {"name": "com.mojang:game:1"},
            ],
        },
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_installer() {
    let site = Site::new("1.7.10", "10.13.4.1614");
    let profile = old_profile(&site).to_string();
    let entries = [
        ("install_profile.json", profile.as_bytes()),
        ("forge-universal.jar", b"universal".as_slice()),
    ];
    site.serve(&entries);
    site.install().await.unwrap();

    let forge = site.library(
        "net/minecraftforge/forge/1.7.10-10.13.4.1614-1.7.10/forge-1.7.10-10.13.4.1614-1.7.10.jar",
    );
    let other = site.library("a/b/1/b-1.jar");
    assert_eq!(std::fs::read(&forge).unwrap(), b"universal");
    assert!(other.is_file());
    let json = site.profile().unwrap();
    assert_eq!(json["inheritsFrom"], "1.7.10");
    let libraries = json["libraries"].as_array().unwrap();
    // The library of the game itself is left to it
    assert_eq!(libraries.len(), 2, "{libraries:?}");
    assert!(json["minecraftArguments"].is_string());

    let hits = site.server.hits();
    site.install().await.unwrap();
    assert_eq!(site.server.hits(), hits);
    std::fs::remove_file(&forge).unwrap();
    std::fs::write(&other, b"damaged").unwrap();
    site.install().await.unwrap();
    assert!(site.server.hits() > hits);
    assert_eq!(std::fs::read(&forge).unwrap(), b"universal");
    assert_eq!(std::fs::read(&other).unwrap(), b"/libs/a/b/1/b-1.jar");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_interrupted_installation_is_not_one() {
    let site = Site::new("1.7.10", "10.13.4.1614");
    let profile = old_profile(&site).to_string();
    let entries = [
        ("install_profile.json", profile.as_bytes()),
        ("forge-universal.jar", b"universal".as_slice()),
    ];
    site.serve(&entries);
    site.libraries.store(false, Ordering::SeqCst);
    let error = site.install().await.unwrap_err();
    assert!(
        matches!(error, ErrorType::Incomplete { libraries: 1, .. }),
        "{error}"
    );
    assert!(site.profile().is_none());
    site.libraries.store(true, Ordering::SeqCst);
    site.install().await.unwrap();
    assert!(site.profile().is_some());

    let site = Site::new("1.7.10", "10.13.4.1614");
    site.serve(&entries[..1]);
    assert!(!site.refused().await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_installer_with_files_in_it() {
    let site = Site::new("1.12.2", "14.23.5.2864");
    let path = "net/minecraftforge/forge/1.12.2-14.23.5.2864/forge-1.12.2-14.23.5.2864.jar";
    let own = |sha1: String| {
        json!({"id": "x", "mainClass": "x", "minecraftArguments": "a", "libraries": [
            {"name": "net.minecraftforge:forge:1.12.2-14.23.5.2864",
             "downloads": {"artifact": {"path": path, "url": "", "sha1": sha1}}},
            site.library_entry("a:b:1", "a/b.jar", Some(&self::sha1(b"/libs/a/b.jar"))),
        ]})
        .to_string()
    };
    let profile = br#"{"spec": 0, "json": "/version.json", "processors": [], "libraries": []}"#;
    let entry = format!("maven/{path}");
    let (good, bad) = (own(sha1(b"forge")), own(sha1(b"another")));
    let mut entries = [
        ("install_profile.json", profile.as_slice()),
        ("version.json", bad.as_bytes()),
        (&entry, b"forge"),
    ];
    site.serve(&entries);
    let error = site.refused().await;
    assert!(error.contains("is damaged"), "{error}");
    assert!(!site.library(path).exists());

    entries[1].1 = good.as_bytes();
    site.serve(&entries);
    site.install().await.unwrap();
    assert_eq!(std::fs::read(site.library(path)).unwrap(), b"forge");
    assert!(site.library("a/b.jar").is_file());
}

fn with_steps(site: &Site, change: impl Fn(&mut Value)) -> Vec<u8> {
    let version = json!({"id": "x", "mainClass": "x", "libraries": [
        site.library_entry("a:b:1", "a/b.jar", None),
    ]});
    let tool = json!({"name": "test:tool:1", "downloads": {"artifact": {
        "path": "test/tool/1/tool-1.jar", "url": "",
    }}});
    let mut profile = json!({
        "json": "/version.json",
        "data": {
            "CLIENT": {"client": "[net:x:1:client]", "server": "[net:x:1:server]"},
            "CLIENT_SHA": {"client": format!("'{}'", sha1(b"the game")), "server": "''"},
            "PATCH": {"client": "/data/client.lzma", "server": "/data/server.lzma"},
        },
        "libraries": [tool, site.library_entry("a:found:1", "a/found.jar", None)],
        "processors": [
            {"sides": ["server"], "jar": "test:absent:1", "args": []},
            {"jar": "test:tool:1", "classpath": ["test:tool:1"],
             "args": ["{MINECRAFT_JAR}", "{CLIENT}"], "outputs": {"{CLIENT}": "{CLIENT_SHA}"}},
            {"sides": ["client"], "jar": "test:tool:1",
             "args": ["{PATCH}", "[net:x:1:patch@lzma]"]},
        ],
    });
    change(&mut profile);
    let class = profile["test class"].as_str().unwrap_or("test.Copy");
    let manifest = format!("Manifest-Version: 1.0\r\nMain-Class: {class}\r\n");
    let tool = zip(&[("META-INF/MANIFEST.MF", manifest.as_bytes())]);
    zip(&[
        ("install_profile.json", profile.to_string().as_bytes()),
        ("version.json", version.to_string().as_bytes()),
        ("maven/test/tool/1/tool-1.jar", &tool),
        ("data/client.lzma", b"patch"),
    ])
}

#[tokio::test(flavor = "multi_thread")]
async fn an_installer_with_steps() {
    let site = Site::new("1.20.1", "47.4.32");
    *site.installer.lock().unwrap() = with_steps(&site, |_| {});
    site.install().await.unwrap();
    let client = site.library("net/x/1/x-1-client.jar");
    assert_eq!(std::fs::read(&client).unwrap(), b"the game");
    let patch = site.library("net/x/1/x-1-patch.lzma");
    assert_eq!(std::fs::read(&patch).unwrap(), b"patch");
    let files = site.profile().unwrap()["files"].clone();
    let expected = json!([
        {"path": "a/found.jar"},
        {"path": "net/x/1/x-1-client.jar", "sha1": sha1(b"the game")},
        {"path": "net/x/1/x-1-patch.lzma"},
    ]);
    assert_eq!(files, expected);

    let hits = site.server.hits();
    site.install().await.unwrap();
    assert_eq!(site.server.hits(), hits);
    std::fs::write(&client, b"damaged").unwrap();
    std::fs::remove_file(site.library("a/found.jar")).unwrap();
    site.install().await.unwrap();
    assert_eq!(std::fs::read(&client).unwrap(), b"the game");
    assert!(site.library("a/found.jar").is_file());
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_steps_leave_nothing() {
    let site = Site::new("1.20.1", "47.4.32");
    let client = site.library("net/x/1/x-1-client.jar");
    let wrong = json!(format!("'{}'", sha1(b"another")));
    for (change, message) in [
        (("test class", json!("test.Fail")), "bad input"),
        (("test class", json!("test.Nothing")), "did not make"),
        (("wrong", wrong.clone()), "damaged"),
    ] {
        *site.installer.lock().unwrap() = with_steps(&site, |profile| match change.0 {
            "wrong" => profile["data"]["CLIENT_SHA"]["client"] = change.1.clone(),
            key => profile[key] = change.1.clone(),
        });
        let error = site.refused().await;
        assert!(error.contains(message), "{error}");
        assert!(error.contains("step 1 of 2"), "{error}");
        assert!(!client.exists());
    }

    // The hashes of these installers are wrong
    let site = Site::new("1.14.4", "28.1.15");
    *site.installer.lock().unwrap() =
        with_steps(&site, |p| p["data"]["CLIENT_SHA"]["client"] = wrong.clone());
    site.install().await.unwrap();
    let files = &site.profile().unwrap()["files"];
    assert!(files[1]["sha1"].is_null(), "{files}");
}

#[tokio::test(flavor = "multi_thread")]
async fn unsafe_installers_are_refused() {
    let site = Site::new("1.20.1", "47.4.32");
    for (at, value) in [
        ("/data/PATCH/client", json!("/../../x")),
        ("/data/CLIENT/client", json!("[..:..:1]")),
        ("/processors/1/args/1", json!("[net:x:..:..]")),
        ("/processors/1/jar", json!("../../x")),
        ("/processors/1/args/0", json!("{NOTHING}")),
        ("/processors/1/args/0", json!("'not closed")),
        (
            "/libraries/1/downloads/artifact/path",
            json!("../../../x.jar"),
        ),
        ("/json", json!("/absent.json")),
    ] {
        *site.installer.lock().unwrap() =
            with_steps(&site, |p| *p.pointer_mut(at).unwrap() = value.clone());
        let error = site.refused().await;
        assert!(!error.contains("exited"), "{at}: {error}");
    }

    let old = Site::new("1.7.10", "10.13.4.1614");
    let mut profile = old_profile(&old);
    profile["install"]["path"] = "a:../../../x:1".into();
    let profile = profile.to_string();
    old.serve(&[
        ("install_profile.json", profile.as_bytes()),
        ("forge-universal.jar", b"universal"),
    ]);
    assert!(old.refused().await.contains("invalid file name"));
    old.serve(&[("install_profile.json", &vec![b' '; 9 << 20])]);
    let error = old.refused().await;
    assert!(error.contains("over 8 MiB"), "{error}");
    *old.installer.lock().unwrap() = b"not an archive".to_vec();
    old.refused().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn absent_versions_are_named() {
    let site = Site::new("1.20.1", "47.0.0");
    assert_eq!(
        site.refused().await,
        "invalid version data: there is no Forge 47.0.0 for Minecraft 1.20.1"
    );
    let site = Site::new("1.20.1", "47.4.32");
    assert_eq!(
        site.refused().await,
        "invalid version data: Forge 47.4.32 for Minecraft 1.20.1 has no installer"
    );
    let site = Site::new("1.5.2", "7.8.1");
    assert!(site.refused().await.contains("1.6 and newer"));
    assert_eq!(site.server.hits(), 0);
    let url = installer_url("", "1.20.1-47.4.32");
    assert!(url.starts_with("/net/minecraftforge/forge/"), "{url}");
}
