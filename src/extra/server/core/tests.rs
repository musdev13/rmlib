//! Installing and changing cores, with a server that stands in for all of theirs.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::net::Sources;
use super::*;
use crate::core::download::test_server::{Server as Web, ok, status};
use crate::extra::instances::Shared;
use crate::extra::server::change::{ChangeWarning, ServerChange};
use crate::extra::server::install::Context;
use crate::extra::server::{Properties, Server, ServerConfig, ServerEvent, VersionChange};

const GAME: &[u8] = b"the game";

fn sha1(bytes: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    let sum = Sha1::digest(bytes);
    sum.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let sum = Sha256::digest(bytes);
    sum.iter().map(|b| format!("{b:02x}")).collect()
}

/// A jar that is made from [`GAME`].
fn paper_jar(base: &str, build: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    // The same bytes every time
    let options =
        zip::write::SimpleFileOptions::default().last_modified_time(zip::DateTime::default());
    zip.start_file("META-INF/download-context", options)
        .unwrap();
    let context = format!("{}\t{base}/game.jar\tmojang_1.21.1.jar", sha256(GAME));
    zip.write_all(context.as_bytes()).unwrap();
    zip.start_file("build", options).unwrap();
    zip.write_all(build.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

fn forge_installer(new: bool) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().last_modified_time(zip::DateTime::default());
    zip.start_file("install_profile.json", options).unwrap();
    let path = "{LIBRARY_DIR}/net/minecraft/server/{MINECRAFT_VERSION}/server.jar";
    let profile = match new {
        true => json!({"serverJarPath": path}),
        false => json!({"install": {}}),
    };
    zip.write_all(profile.to_string().as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

struct Home {
    tmp: tempfile::TempDir,
    web: Web,
    servers: Servers,
    context: Context,
    /// Addresses that are not found now.
    broken: Arc<Mutex<Vec<&'static str>>>,
}

impl Home {
    fn new() -> Self {
        let broken: Arc<Mutex<Vec<&'static str>>> = Arc::default();
        let missing = Arc::clone(&broken);
        let web = Web::route(move |_, path, stream| {
            use std::net::TcpStream;
            let base = format!("http://{}", stream.local_addr().unwrap());
            let send =
                |stream: &mut TcpStream, json: Value| ok(stream, json.to_string().as_bytes());
            if missing
                .lock()
                .unwrap()
                .iter()
                .any(|part| path.contains(part))
            {
                return status(stream, 404);
            }
            let paper = |id: u32, channel: &str| {
                let id = id.to_string();
                json!({"id": id.parse::<u32>().unwrap(), "time": "2025-01-01", "channel": channel,
                    "downloads": {"server:default": {
                        "url": format!("{base}/paper/{id}.jar"),
                        "size": paper_jar(&base, &id).len(),
                        "checksums": {"sha256": sha256(&paper_jar(&base, &id))}}}})
            };
            let library = |name: &str| json!({"name": name, "url": format!("{base}/maven/")});
            let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
            match parts[..] {
                ["game.jar"] => ok(stream, GAME),
                ["fill", "projects", "paper", "versions", version, "builds"] => match version {
                    "1.21.1" => send(
                        stream,
                        json!([paper(3, "BETA"), paper(2, "STABLE"), paper(1, "STABLE")]),
                    ),
                    "1.21.4" => send(stream, json!([paper(5, "ALPHA"), paper(4, "ALPHA")])),
                    _ => status(stream, 404),
                },
                ["paper", file] => {
                    ok(stream, &paper_jar(&base, file.trim_end_matches(".jar")));
                }
                ["purpur", "purpur"] => send(
                    stream,
                    json!({"metadata": {"current": "1.21.1"}, "versions": ["1.21.1", "1.21.4"]}),
                ),
                ["purpur", "purpur", _] => {
                    let entry = |build, result| json!({"build": build, "result": result});
                    // As asked for with `detailed=true`
                    let all = [
                        entry("7", "SUCCESS"),
                        entry("8", "SUCCESS"),
                        entry("9", "FAILURE"),
                    ];
                    send(stream, json!({"builds": {"all": all}}));
                }
                ["purpur", "purpur", _, _] => {
                    use md5::{Digest, Md5};
                    let sum = Md5::digest(paper_jar(&base, "purpur"));
                    let sum: String = sum.iter().map(|b| format!("{b:02x}")).collect();
                    send(
                        stream,
                        json!({"result": "SUCCESS", "timestamp": 1_730_406_106_810_u64, "md5": sum}),
                    );
                }
                ["purpur", "purpur", _, _, "download"] => ok(stream, &paper_jar(&base, "purpur")),
                [
                    "fabric" | "quilt",
                    "versions",
                    "loader",
                    "1.21.1" | "1.21.4",
                ] => send(
                    stream,
                    json!([{"loader": {"version": "0.17.0", "stable": true}},
                        {"loader": {"version": "0.16.0", "stable": false}}]),
                ),
                ["fabric", "versions", "loader", _, build, "server", "json"] => send(
                    stream,
                    json!({"mainClass": "net.fabricmc.KnotServer",
                        "arguments": {"jvm": ["-XX:-UseBASE64Intrinsics"]},
                        "libraries": [
                            {"name": "org.ow2.asm:asm:9.8", "url": format!("{base}/maven/"),
                                "sha1": sha1(b"/maven/org/ow2/asm/asm/9.8/asm-9.8.jar")},
                            library(&format!("net.fabricmc:fabric-loader:{build}"))]}),
                ),
                ["quilt", "versions", "loader", _, build, "server", "json"] => send(
                    stream,
                    json!({"mainClass": "org.quiltmc.KnotServer", "arguments": {"game": []},
                        "libraries": [library("org.quiltmc:quilt-config:1.3.1"),
                            library(&format!("org.quiltmc:quilt-loader:{build}"))]}),
                ),
                [
                    "neoforge",
                    "net",
                    "neoforged",
                    "neoforge",
                    "maven-metadata.xml",
                ] => ok(
                    stream,
                    b"<metadata><versions><version>21.1.1</version><version>21.1.2</version>\
                        <version>21.1.3-beta</version></versions></metadata>",
                ),
                [
                    "forge",
                    "net",
                    "minecraftforge",
                    "forge",
                    "maven-metadata.xml",
                ] => ok(
                    stream,
                    b"<metadata><versions><version>1.21.1-52.0.9</version>\
                        <version>1.21.1-52.1.0-x</version><version>1.21.4-54.0.1</version>\
                        </versions></metadata>",
                ),
                ["forge", .., "forge-1.21.1-52.1.0-x-installer.jar"] => {
                    ok(stream, &forge_installer(true));
                }
                ["forge", .., "forge-1.21.1-52.0.9-installer.jar"] => {
                    ok(stream, &forge_installer(false));
                }
                [.., "forge-1.21.1-52.1.0-x-installer.jar.sha256"] => {
                    ok(stream, sha256(&forge_installer(true)).as_bytes());
                }
                [.., "forge-1.21.1-52.0.9-installer.jar.sha256"] => status(stream, 404),
                [.., "forge-1.21.1-52.0.9-installer.jar.sha1"] => {
                    ok(stream, sha1(&forge_installer(false)).as_bytes());
                }
                _ if path.ends_with(".jar") => ok(stream, path.as_bytes()),
                _ if path.ends_with(".jar.sha256") => {
                    let file = path.trim_end_matches(".sha256");
                    ok(
                        stream,
                        format!("{}  x.jar\n", sha256(file.as_bytes())).as_bytes(),
                    );
                }
                _ => status(stream, 404),
            }
        });
        let tmp = tempfile::tempdir().unwrap();
        let versions = tmp.path().join("versions");
        for (id, time) in [("1.21.1", "2024-08-08"), ("1.21.4", "2024-12-03")] {
            let json = json!({"id": id, "releaseTime": time,
                "javaVersion": {"component": "java-runtime-test", "majorVersion": 99},
                "downloads": {"server": {"url": web.url("/game.jar"), "sha1": sha1(GAME), "size": GAME.len()}}});
            std::fs::create_dir_all(versions.join(id)).unwrap();
            let file = versions.join(id).join(format!("{id}.json"));
            std::fs::write(file, json.to_string()).unwrap();
        }
        let context = Context {
            shared: Shared {
                versions,
                assets: tmp.path().join("assets"),
                libs: tmp.path().join("libs"),
                runtime: tmp.path().join("runtime"),
                offline: false,
            },
            sources: Sources {
                fill: web.url("/fill"),
                purpur: web.url("/purpur"),
                fabric: web.url("/fabric"),
                quilt: web.url("/quilt"),
                neoforge: web.url("/neoforge"),
                forge: web.url("/forge"),
            },
        };
        Self {
            servers: Servers::at(tmp.path().join("servers")),
            tmp,
            web,
            context,
            broken,
        }
    }

    fn create(&self, core: ServerCore, build: Option<&str>) -> Server {
        let mut config = ServerConfig::new("1.21.1");
        config.java = Some(self.java());
        let core = CoreChoice::new(core, build);
        let properties = Properties::new_server();
        let made = self
            .servers
            .create_with_core("my", &config, &properties, &core);
        made.unwrap()
    }

    /// Plays the installer of NeoForge; `FAIL` beside it makes it fail.
    fn java(&self) -> PathBuf {
        let java = self.tmp.path().join("java");
        let script = r#"#!/bin/sh
[ "$1 $2 $3 $4" = "-jar installer.jar --installServer server" ] || exit 9
dir=server/libraries/net/neoforged/neoforge/21.1.2
mkdir -p $dir server/libraries/a
echo half > server/libraries/a/a.jar
[ -f "$(dirname "$0")/FAIL" ] && { echo "no luck"; exit 1; }
echo args > $dir/unix_args.txt; echo args > $dir/win_args.txt; echo x > server/run.sh
"#;
        std::fs::write(&java, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&java, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        java
    }

    async fn install(&self) -> Result<Vec<(String, bool)>, ServerError> {
        let chosen = Mutex::new(Vec::new());
        let events = |event| {
            if let ServerEvent::ChosenBuild { build, stable, .. } = event {
                chosen.lock().unwrap().push((build, stable));
            }
        };
        self.servers
            .install_from(&self.context, "my", &events)
            .await?;
        Ok(chosen.into_inner().unwrap())
    }

    async fn change(&self, change: ServerChange) -> Result<VersionChange, ServerError> {
        self.servers
            .change_from(&self.context, "my", &change, &|_| {})
            .await
    }

    fn command(&self) -> Vec<String> {
        let server = self.servers.get("my").unwrap();
        server.command_with(&self.context.shared).unwrap().1
    }

    /// Every file of the server with its content.
    fn files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(dir: &Path, files: &mut Vec<(PathBuf, Vec<u8>)>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, files);
                } else if !path.ends_with("lock") && !path.ends_with("busy") {
                    files.push((path.clone(), std::fs::read(&path).unwrap()));
                }
            }
        }
        let mut files = Vec::new();
        walk(&self.servers.dir("my").unwrap(), &mut files);
        files.sort();
        files
    }
}

fn change(core: ServerCore) -> ServerChange {
    ServerChange {
        core: Some(core),
        ..ServerChange::default()
    }
}

fn to_version(version: &str) -> ServerChange {
    ServerChange {
        version: Some(version.into()),
        ..ServerChange::default()
    }
}

#[test]
fn names_and_loaders() {
    for core in ServerCore::ALL {
        assert_eq!(ServerCore::parse(core.as_str()), Some(core));
        assert_eq!(json!(core), core.as_str());
        // Its own is the first
        assert!(core.loaders().first().is_none_or(|l| *l == core.as_str()));
        assert_eq!(core.content_dir().is_none(), core.loaders().is_empty());
    }
    assert_eq!(ServerCore::parse("NeoForge"), Some(ServerCore::NeoForge));
    assert_eq!(ServerCore::parse("spigot"), None);
    for bad in [
        "", "..", "../1", "a/b", "1..2", "-1", "1 2", "1;2", "1:2", "1.",
    ] {
        assert!(!is_build(bad), "{bad}");
    }
    assert!(is_build("0.16.3+mixin.0.8.7") && is_build("26.4.1.5-beta"));
}

#[tokio::test]
async fn builds_come_from_the_core() {
    let home = Home::new();
    let list = async |core, version| {
        let builds = builds(&home.context.sources, core, version).await.unwrap();
        let ids: Vec<_> = builds.iter().map(|b| b.id.clone()).collect();
        (
            ids.join(" "),
            default_build(&builds).map(|b| (b.id.clone(), b.stable)),
        )
    };
    let build = |id: &str, stable| Some((id.to_string(), stable));
    for (core, version, ids, chosen) in [
        (ServerCore::Paper, "1.21.1", "3 2 1", build("2", true)),
        (ServerCore::Paper, "1.21.4", "5 4", build("5", false)),
        (ServerCore::Paper, "1.0", "", None),
        (ServerCore::Purpur, "1.21.1", "8 7", build("8", true)),
        (ServerCore::Purpur, "1.21.4", "8 7", build("8", false)),
        (
            ServerCore::Fabric,
            "1.21.1",
            "0.17.0 0.16.0",
            build("0.17.0", true),
        ),
        (ServerCore::Quilt, "1.0", "", None),
        (
            ServerCore::NeoForge,
            "1.21.1",
            "21.1.3-beta 21.1.2 21.1.1",
            build("21.1.2", true),
        ),
        (ServerCore::NeoForge, "1.21.4", "", None),
        (
            ServerCore::Forge,
            "1.21.1",
            "52.1.0 52.0.9",
            build("52.1.0", true),
        ),
        (ServerCore::Forge, "1.20", "", None),
        (ServerCore::Vanilla, "1.21.1", "", None),
    ] {
        assert_eq!(
            list(core, version).await,
            (ids.to_string(), chosen),
            "{core} {version}"
        );
    }
}

#[tokio::test]
async fn a_core_is_installed_once_and_stays() {
    let home = Home::new();
    let server = home.create(ServerCore::Paper, None);
    assert!(home.servers.installed_core("my").unwrap().is_none());
    assert_eq!(home.install().await.unwrap(), [("2".to_string(), true)]);
    assert_eq!(
        std::fs::read(server.dir.join("cache/mojang_1.21.1.jar")).unwrap(),
        GAME
    );
    let known = home.servers.installed_core("my").unwrap().unwrap();
    assert_eq!(
        (known.core, known.build.unwrap().id.as_str()),
        (ServerCore::Paper, "2")
    );
    let status = home.servers.status("my").unwrap();
    assert_eq!(
        (status.core, status.build.as_deref()),
        (ServerCore::Paper, Some("2"))
    );
    // Nothing is chosen, and still it is not looked for again
    assert_eq!(
        server.core().unwrap(),
        CoreChoice::new(ServerCore::Paper, None)
    );
    let hits = home.web.hits();
    assert!(home.install().await.unwrap().is_empty());
    assert_eq!(home.web.hits(), hits);
    assert_eq!(
        home.command(),
        [
            "-Xmx4G",
            "-Dlog4j2.formatMsgNoLookups=true",
            "-Dfile.encoding=UTF-8",
            "-Dstdin.encoding=UTF-8",
            "-Dstdout.encoding=UTF-8",
            "-Dstderr.encoding=UTF-8",
            "-Dterminal.jline=false",
            "-Dterminal.ansi=false",
            "-jar",
            "server.jar",
            "nogui"
        ]
    );
    // A damaged one is replaced by the same build
    std::fs::write(server.dir.join("server.jar"), "x").unwrap();
    assert_eq!(home.install().await.unwrap()[0].0, "2");
}

#[tokio::test]
async fn loaders_start_through_a_class_path() {
    for (core, first, loader, main, jar) in [
        (
            ServerCore::Fabric,
            "org/ow2/asm/asm/9.8/asm-9.8.jar",
            "net/fabricmc/fabric-loader/0.17.0/fabric-loader-0.17.0.jar",
            "net.fabricmc.KnotServer",
            "-Dfabric.gameJarPath=server.jar",
        ),
        (
            ServerCore::Quilt,
            "org/quiltmc/quilt-config/1.3.1/quilt-config-1.3.1.jar",
            "org/quiltmc/quilt-loader/0.17.0/quilt-loader-0.17.0.jar",
            "org.quiltmc.KnotServer",
            "-Dloader.gameJarPath=server.jar",
        ),
    ] {
        let home = Home::new();
        let server = home.create(core, None);
        home.install().await.unwrap();
        assert_eq!(std::fs::read(server.dir.join("server.jar")).unwrap(), GAME);
        let separator = if cfg!(windows) { ";" } else { ":" };
        let path = format!("libraries/{first}{separator}libraries/{loader}");
        let command = home.command();
        assert!(command.contains(&jar.to_string()), "{command:?}");
        let more = command.contains(&"-XX:-UseBASE64Intrinsics".to_string());
        assert_eq!(more, core == ServerCore::Fabric);
        assert_eq!(command[command.len() - 4..], ["-cp", &path, main, "nogui"]);
        std::fs::remove_file(server.dir.join("libraries").join(first)).unwrap();
        let missing = server.command_with(&home.context.shared).unwrap_err();
        assert!(matches!(missing, ServerError::NotInstalled(_)), "{missing}");
        home.install().await.unwrap();
        home.command();
    }
}

#[cfg(unix)]
#[tokio::test]
async fn the_installer_of_neoforge_works_beside_the_server() {
    let home = Home::new();
    let server = home.create(ServerCore::NeoForge, None);
    let before = home.files();
    std::fs::write(home.tmp.path().join("FAIL"), "").unwrap();
    let error = home.install().await.unwrap_err().to_string();
    assert!(error.contains("no luck"), "{error}");
    assert_eq!(home.files(), before);
    std::fs::remove_file(home.tmp.path().join("FAIL")).unwrap();
    home.install().await.unwrap();
    let command = home.command();
    assert_eq!(
        command[command.len() - 2..],
        [
            "@libraries/net/neoforged/neoforge/21.1.2/unix_args.txt",
            "nogui"
        ]
    );
    assert!(!server.dir.join("run.sh").exists() && !server.dir.join("server.jar").exists());
    let hits = home.web.hits();
    home.install().await.unwrap();
    assert_eq!(home.web.hits(), hits);
}

/// Plays the installer of Forge: with `game` in its place it makes `made`.
fn forge_java(home: &Home, game: &str, made: &[&str]) -> PathBuf {
    let dirs = |file: &str| file.rsplit_once('/').map(|(dir, _)| dir.to_string());
    let mut script = String::new();
    if cfg!(windows) {
        let game = game.replace('/', "\\");
        script.push_str(
            "@echo off\r\nif not \"%*\"==\"-jar ../installer.jar --installServer\" exit /b 9\r\n",
        );
        script.push_str(&format!(
            "if not exist {game} (echo no game& exit /b 8)\r\n"
        ));
        for file in made {
            if let Some(dir) = dirs(file) {
                script.push_str(&format!("mkdir {} 2>nul\r\n", dir.replace('/', "\\")));
            }
            script.push_str(&format!("echo x> {}\r\n", file.replace('/', "\\")));
        }
    } else {
        script.push_str(
            "#!/bin/sh\n[ \"$*\" = \"-jar ../installer.jar --installServer\" ] || exit 9\n",
        );
        script.push_str(&format!("[ -f {game} ] || {{ echo no game; exit 8; }}\n"));
        for file in made {
            if let Some(dir) = dirs(file) {
                script.push_str(&format!("mkdir -p {dir}\n"));
            }
            script.push_str(&format!("echo x > {file}\n"));
        }
    }
    let java = home.tmp.path().join("forge-java.cmd");
    std::fs::write(&java, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&java, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    java
}

#[tokio::test]
async fn both_kinds_of_forge_installers_work_beside_the_server() {
    let arguments = "libraries/net/minecraftforge/forge/1.21.1-52.1.0-x";
    let file = format!("{arguments}/{}", arguments_file());
    let new = "libraries/net/minecraft/server/1.21.1/server.jar";
    let old = "minecraft_server.1.21.1.jar";
    for (build, game, made, start) in [
        (
            "52.1.0",
            new,
            vec![&*file, "run.sh", "installer.log", "forge-52.1.0-shim.jar"],
            vec![format!("@{file}")],
        ),
        (
            "52.0.9",
            old,
            vec![
                "libraries/a/a.jar",
                "installer.log",
                "forge-1.21.1-52.0.9.jar",
            ],
            vec!["-jar".into(), "forge-1.21.1-52.0.9.jar".into()],
        ),
    ] {
        let home = Home::new();
        let mut server = home.create(ServerCore::Forge, Some(build));
        let before = home.files();
        server.config.java = Some(forge_java(&home, "absent", &made));
        home.servers.save(&server).unwrap();
        let error = home.install().await.unwrap_err().to_string();
        assert!(error.contains("no game"), "{error}");

        forge_java(&home, game, &made);
        home.install().await.unwrap();
        let command = home.command();
        assert!(command.contains(&"-Dterminal.jline=false".to_string()));
        let start: Vec<_> = start.into_iter().chain(["nogui".into()]).collect();
        assert_eq!(command[command.len() - start.len()..], start);
        assert_eq!(std::fs::read(server.dir.join(game)).unwrap(), GAME);
        for left in ["run.sh", "installer.log", "server.jar"] {
            assert!(!server.dir.join(left).exists(), "{left}");
        }
        let hits = home.web.hits();
        home.install().await.unwrap();
        assert_eq!(home.web.hits(), hits);

        home.change(change(ServerCore::Vanilla)).await.unwrap();
        let left = home.files();
        let left = left.iter().filter(|(path, _)| {
            !path.ends_with("installed.json") && !before.iter().any(|(b, _)| b == path)
        });
        let left: Vec<_> = left.map(|(path, _)| path.file_name().unwrap()).collect();
        assert_eq!(left, ["server.jar"], "{build}");
    }
}

#[tokio::test]
async fn whatever_fails_the_server_stays() {
    for (core, broken) in [
        (ServerCore::Paper, "/paper/2.jar"),
        (ServerCore::Purpur, "/download"),
        (ServerCore::Fabric, "/maven/org"),
        (ServerCore::Fabric, "fabric-loader-0.17.0.jar.sha"),
        (ServerCore::Quilt, "quilt-loader-0.17.0.jar"),
        (ServerCore::NeoForge, "installer.jar.sha"),
        (ServerCore::Forge, "installer.jar.sha"),
    ] {
        let home = Home::new();
        let server = home.create(ServerCore::Vanilla, None);
        home.install().await.unwrap();
        std::fs::create_dir(server.dir.join("world")).unwrap();
        std::fs::write(server.dir.join("world/level.dat"), "world").unwrap();
        let before = home.files();
        home.broken.lock().unwrap().push(broken);
        let error = home.change(change(core)).await.unwrap_err();
        assert!(matches!(error, ServerError::Core { .. }), "{core} {error}");
        assert_eq!(home.files(), before, "{core} {broken}");
        assert_eq!(home.command().last().unwrap(), "nogui");
    }

    // All is downloaded, and one file cannot take its place
    let home = Home::new();
    let server = home.create(ServerCore::Paper, None);
    home.install().await.unwrap();
    std::fs::write(server.dir.join("libraries"), "in the way").unwrap();
    let before = home.files();
    let error = home.change(change(ServerCore::Fabric)).await.unwrap_err();
    assert!(matches!(error, ServerError::Io { .. }), "{error}");
    assert_eq!(home.files(), before);
}

#[tokio::test]
async fn a_core_is_changed_with_all_that_belongs_to_it() {
    let home = Home::new();
    let server = home.create(ServerCore::Vanilla, None);
    home.install().await.unwrap();
    let write = |path: &str| {
        let path = server.dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    };
    write("world/level.dat");
    write("world/DIM-1/region/r.0.0.mca");
    write("mods/a.jar");
    write("mods/config.txt");

    // Another Java given with the change is the one it is made with
    let java = server.config.java.clone();
    let mut lost = home.servers.get("my").unwrap();
    lost.config.java = Some(home.tmp.path().join("gone/java"));
    home.servers.save(&lost).unwrap();
    assert!(home.change(change(ServerCore::Paper)).await.is_err());
    let mut to_paper = change(ServerCore::Paper);
    to_paper.java = Some(java.clone());
    // What is saved meanwhile stays
    let events = |event: ServerEvent| {
        if matches!(event, ServerEvent::ChosenBuild { .. }) {
            let mut other = home.servers.get("my").unwrap();
            other.config.ram = Some("3G".into());
            home.servers.save(&other).unwrap();
        }
    };
    let done = home
        .servers
        .change_from(&home.context, "my", &to_paper, &events)
        .await
        .unwrap();
    let config = home.servers.get("my").unwrap().config;
    assert_eq!((config.java, config.ram), (java, Some("3G".into())));
    assert_eq!(
        (done.from_core, done.to_core),
        (ServerCore::Vanilla, ServerCore::Paper)
    );
    assert_eq!(
        (done.from_build, done.to_build.as_deref()),
        (None, Some("2"))
    );
    assert!(done.backup.is_some() && done.stable);
    // Paper moves the Nether by itself
    let mods = server.dir.join("mods");
    let unused = |files| ChangeWarning::UnusedContent {
        dir: mods.clone(),
        files,
    };
    assert_eq!(done.warnings, [unused(1)]);
    // Nothing newer: nothing is done
    let again = home.change(ServerChange::default()).await.unwrap();
    assert!(again.backup.is_none() && again.warnings.is_empty());

    // An unstable one because there is no other, and that is told
    let done = home.change(to_version("1.21.4")).await.unwrap();
    assert_eq!((done.to_build.as_deref(), done.stable), (Some("5"), false));
    let none = home.change(change(ServerCore::NeoForge)).await.unwrap_err();
    assert_eq!(
        none.to_string(),
        "NeoForge has no build for Minecraft 1.21.4"
    );
    let older = home.change(to_version("1.21.1")).await.unwrap_err();
    assert!(matches!(older, ServerError::Downgrade { .. }));

    // The Nether as Paper keeps it is not seen by the others
    write("world_nether/DIM-1/region/r.0.0.mca");
    write("plugins/b.jar");
    let mut back = change(ServerCore::Fabric);
    back.build = Some("0.16.0".into());
    let done = home.change(back).await.unwrap();
    assert!(!done.stable);
    let mods = ChangeWarning::ContentMayNotFit {
        dir: mods.clone(),
        files: 1,
    };
    let plugins = ChangeWarning::UnusedContent {
        dir: server.dir.join("plugins"),
        files: 1,
    };
    let nether = ChangeWarning::UnseenDimensions(vec![server.dir.join("world_nether/DIM-1")]);
    assert_eq!(done.warnings, [mods, plugins, nether]);
    // What only Paper needed is gone, and nothing of the user
    assert!(!server.dir.join("cache/mojang_1.21.1.jar").exists());
    assert!(server.dir.join("plugins/b.jar").is_file());
    assert_eq!(
        server.core().unwrap(),
        CoreChoice::new(ServerCore::Fabric, Some("0.16.0"))
    );

    // A chosen loader stays with another Minecraft version
    let mut down = to_version("1.21.1");
    down.allow_downgrade = true;
    let done = home.change(down).await.unwrap();
    assert_eq!(done.to_build.as_deref(), Some("0.16.0"));
    // Until the newest is asked for
    let done = home.change(ServerChange::default()).await.unwrap();
    assert_eq!(done.to_build.as_deref(), Some("0.17.0"));
    assert_eq!(
        server.core().unwrap(),
        CoreChoice::new(ServerCore::Fabric, None)
    );

    let vanilla = home.change(change(ServerCore::Vanilla)).await.unwrap();
    assert_eq!(vanilla.to_build, None);
    let stored = std::fs::read_to_string(server.dir.join("rml-server.json")).unwrap();
    assert!(!stored.contains("core"), "{stored}");
    let wrong = ServerChange {
        build: Some("1".into()),
        ..ServerChange::default()
    };
    assert!(matches!(
        home.change(wrong).await,
        Err(ServerError::InvalidSettings(_))
    ));
}

#[tokio::test]
async fn a_missing_build_is_named() {
    let home = Home::new();
    home.create(ServerCore::Paper, Some("9"));
    let error = home.install().await.unwrap_err().to_string();
    assert_eq!(error, "Paper has no build 9 for Minecraft 1.21.1");
}

// As written before there were cores
#[tokio::test]
async fn an_old_server_is_not_downloaded_again() {
    let home = Home::new();
    let server = home.create(ServerCore::Vanilla, None);
    let stored = std::fs::read_to_string(server.dir.join("rml-server.json")).unwrap();
    assert!(!stored.contains("core"));
    std::fs::write(server.dir.join("server.jar"), GAME).unwrap();
    std::fs::create_dir_all(server.dir.join("rml-host")).unwrap();
    let old = json!({"version": "1.21.1", "sha1": sha1(GAME), "java_component": "java-runtime-test",
        "java_major": 99, "log_config": false, "release_time": "2024-08-08"});
    std::fs::write(server.dir.join("rml-host/installed.json"), old.to_string()).unwrap();
    home.install().await.unwrap();
    assert_eq!(home.web.hits(), 0);
    assert_eq!(
        home.command(),
        [
            "-Xmx4G",
            "-Dlog4j2.formatMsgNoLookups=true",
            "-Dfile.encoding=UTF-8",
            "-Dstdin.encoding=UTF-8",
            "-Dstdout.encoding=UTF-8",
            "-Dstderr.encoding=UTF-8",
            "-jar",
            "server.jar",
            "nogui"
        ]
    );
    // Its jar is what Fabric needs too
    home.change(change(ServerCore::Fabric)).await.unwrap();
    assert_eq!(std::fs::read(server.dir.join("server.jar")).unwrap(), GAME);
}

#[test]
fn unknown_or_wrong_cores_are_refused() {
    let home = Home::new();
    let server = home.create(ServerCore::Vanilla, None);
    let file = server.dir.join("rml-server.json");
    for keys in [
        r#""core":"spigot""#,
        r#""core":7"#,
        r#""core":"paper","core_version":"../1""#,
        r#""core_version":"1""#,
        r#""core":"custom""#,
        r#""core":"custom","jar":"../a.jar""#,
        r#""core":"custom","jar":"a.jar","core_version":"1""#,
        r#""jar":"a.jar""#,
    ] {
        std::fs::write(&file, format!(r#"{{"version_id":"1.21.1",{keys}}}"#)).unwrap();
        assert!(
            matches!(server.core(), Err(ServerError::InvalidSettings(_))),
            "{keys}"
        );
    }
}

/// An empty jar but for the entry `name`.
fn own_jar(name: &str, content: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file(name, options).unwrap();
    zip.write_all(content.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

impl Home {
    /// A directory as the user makes it by hand.
    fn by_hand(&self, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let dir = self.servers.root().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, content) in files {
            std::fs::write(dir.join(file), content).unwrap();
        }
        dir
    }

    fn adopt(&self, jar: &str) -> Server {
        let mut config = ServerConfig::new("1.21.1");
        config.java = Some(self.java());
        self.servers.adopt("my", &config, jar).unwrap()
    }
}

#[test]
fn directories_with_a_jar_are_found_and_adopted() {
    let home = Home::new();
    assert!(home.servers.found().unwrap().is_empty());
    home.create(ServerCore::Vanilla, None);
    let jar = own_jar("a", "b");
    let inside = own_jar("version.json", r#"{"id":"1.21.4"}"#);
    let dir = home.by_hand("beta 1.7.3", &[("z.jar", &jar), ("a.txt", b"x")]);
    home.by_hand("own", &[("b.jar", &jar), ("a.jar", &inside)]);
    home.by_hand("empty", &[("a.txt", b"x")]);
    home.by_hand(".rml-tmp-1", &[("a.jar", &jar)]);

    let found = home.servers.found().unwrap();
    let short: Vec<_> = found
        .iter()
        .map(|f| (f.name.as_str(), f.jars.join(" "), f.version.as_deref()))
        .collect();
    assert_eq!(
        short,
        [
            ("beta 1.7.3", "z.jar".to_string(), Some("b1.7.3")),
            ("own", "a.jar b.jar".to_string(), Some("1.21.4")),
        ]
    );
    assert_eq!(home.servers.names().unwrap(), ["my"]);

    let config = ServerConfig::new("b1.7.3");
    for bad in ["../z.jar", "missing.jar", "a.txt"] {
        let error = home.servers.adopt("beta 1.7.3", &config, bad).unwrap_err();
        assert!(matches!(error, ServerError::InvalidSettings(_)), "{error}");
    }
    assert!(!dir.join("rml-server.json").exists() && !dir.join("server.properties").exists());
    let server = home.servers.adopt("beta 1.7.3", &config, "z.jar").unwrap();
    assert_eq!(server.core().unwrap(), CoreChoice::custom("z.jar"));
    assert!(server.properties_file().is_file());
    assert_eq!(std::fs::read(dir.join("z.jar")).unwrap(), jar);
    assert!(matches!(
        home.servers.adopt("beta 1.7.3", &config, "z.jar"),
        Err(ServerError::AlreadyExists(_))
    ));
    assert_eq!(home.servers.found().unwrap().len(), 1);

    let dir = home.by_hand("own", &[("server.properties", b"motd=mine\n")]);
    home.servers.adopt("own", &config, "b.jar").unwrap();
    assert_eq!(
        std::fs::read(dir.join("server.properties")).unwrap(),
        b"motd=mine\n"
    );
}

#[test]
fn a_server_is_created_with_a_copy_of_a_jar() {
    let home = Home::new();
    let config = ServerConfig::new("b1.7.3");
    let properties = Properties::new_server();
    let create = |jar: &Path| home.servers.create_custom("my", &config, &properties, jar);
    assert!(create(&home.tmp.path().join("missing.jar")).is_err());
    assert!(create(&home.tmp.path().join("java")).is_err());
    assert_eq!(std::fs::read_dir(home.servers.root()).unwrap().count(), 0);
    let source = home.tmp.path().join("craftbukkit-1060.jar");
    std::fs::write(&source, "jar").unwrap();
    let server = create(&source).unwrap();
    assert_eq!(
        server.core().unwrap(),
        CoreChoice::custom("craftbukkit-1060.jar")
    );
    assert_eq!(
        std::fs::read(server.dir.join("craftbukkit-1060.jar")).unwrap(),
        b"jar"
    );
    assert!(source.is_file());
}

#[tokio::test]
async fn a_jar_of_the_users_own_is_run_as_it_is() {
    let home = Home::new();
    let dir = home.by_hand("my", &[("mine.jar", b"not a zip")]);
    home.adopt("mine.jar");
    let error = home.install().await.unwrap_err();
    assert!(matches!(error, ServerError::InvalidSettings(_)), "{error}");
    std::fs::write(dir.join("mine.jar"), own_jar("a", "b")).unwrap();
    assert!(home.install().await.unwrap().is_empty());
    assert_eq!(
        home.command(),
        [
            "-Xmx4G",
            "-Dlog4j2.formatMsgNoLookups=true",
            "-Dfile.encoding=UTF-8",
            "-Dstdin.encoding=UTF-8",
            "-Dstdout.encoding=UTF-8",
            "-Dstderr.encoding=UTF-8",
            "-Dterminal.jline=false",
            "-Dterminal.ansi=false",
            "-jar",
            "mine.jar",
            "nogui"
        ]
    );
    // Replaced by hand, and installed again without any network
    std::fs::write(dir.join("mine.jar"), "another").unwrap();
    home.broken.lock().unwrap().push("/");
    home.install().await.unwrap();
    home.command();
    assert_eq!(home.web.hits(), 0);
    assert_eq!(std::fs::read(dir.join("mine.jar")).unwrap(), b"another");

    std::fs::remove_file(dir.join("mine.jar")).unwrap();
    let error = home.install().await.unwrap_err().to_string();
    assert!(error.contains("mine.jar"), "{error}");
}

#[tokio::test]
async fn the_users_server_jar_is_never_replaced() {
    let jar = own_jar("a", "b");
    for core in ServerCore::ALL {
        if core == ServerCore::Custom {
            continue;
        }
        let home = Home::new();
        home.by_hand("my", &[("server.jar", &jar)]);
        home.adopt("server.jar");
        home.install().await.unwrap();
        let before = home.files();
        let error = home.change(change(core)).await.unwrap_err();
        assert!(matches!(error, ServerError::InvalidSettings(_)), "{error}");
        assert_eq!(home.files(), before);
        assert_eq!(home.web.hits(), 0);
    }
    // Nor after the file of settings was edited by hand
    let home = Home::new();
    let dir = home.by_hand("my", &[("server.jar", &jar)]);
    home.adopt("server.jar");
    home.install().await.unwrap();
    std::fs::write(dir.join("rml-server.json"), r#"{"version_id":"1.21.1"}"#).unwrap();
    assert!(home.install().await.is_err());
    assert_eq!(std::fs::read(dir.join("server.jar")).unwrap(), jar);
    assert_eq!(home.web.hits(), 0);
}

#[tokio::test]
async fn a_forge_jar_of_the_users_own() {
    let forge = "forge-1.21.1-52.0.9.jar";
    let game = "minecraft_server.1.21.1.jar";
    let jar = own_jar("a", "b");
    let home = Home::new();
    let dir = home.by_hand("my", &[(forge, &jar)]);
    let mut server = home.adopt(forge);
    home.install().await.unwrap();
    server.config.java = Some(forge_java(&home, game, &[forge, "libraries/a.jar"]));
    home.servers.save(&server).unwrap();
    let before = home.files();
    let to_forge = || ServerChange {
        build: Some("52.0.9".into()),
        ..change(ServerCore::Forge)
    };
    let error = home.change(to_forge()).await.unwrap_err();
    assert!(error.to_string().contains("is yours"), "{error}");
    assert_eq!(home.files(), before);

    std::fs::remove_file(dir.join(forge)).unwrap();
    home.change(to_forge()).await.unwrap();
    let made = std::fs::read(dir.join(forge)).unwrap();
    std::fs::write(dir.join(forge), &jar).unwrap();
    let record = dir.join("rml-host/installed.json");
    let known = std::fs::read_to_string(&record).unwrap();
    std::fs::write(&record, known.replace(&sha1(&made), &sha1(&jar))).unwrap();
    let to_custom = ServerChange {
        jar: Some(forge.into()),
        ..change(ServerCore::Custom)
    };
    home.change(to_custom).await.unwrap();
    for file in [forge, game, "libraries/a.jar"] {
        assert!(dir.join(file).is_file(), "{file}");
    }
}

#[tokio::test]
async fn a_server_becomes_custom_and_back() {
    let home = Home::new();
    let server = home.create(ServerCore::Vanilla, None);
    home.install().await.unwrap();
    let jar = own_jar("a", "b");
    std::fs::write(server.dir.join("mine.jar"), &jar).unwrap();
    let to_custom = |jar: &str| ServerChange {
        core: Some(ServerCore::Custom),
        jar: Some(jar.into()),
        ..ServerChange::default()
    };
    assert!(home.change(change(ServerCore::Custom)).await.is_err());

    // The file of Mojang, as far as the record tells, becomes the user's: it stays
    std::fs::write(server.dir.join("server.jar"), &jar).unwrap();
    let record = server.dir.join("rml-host/installed.json");
    let known = std::fs::read_to_string(&record).unwrap();
    std::fs::write(&record, known.replace(&sha1(GAME), &sha1(&jar))).unwrap();
    home.change(to_custom("server.jar")).await.unwrap();
    assert_eq!(std::fs::read(server.dir.join("server.jar")).unwrap(), jar);
    home.change(to_custom("mine.jar")).await.unwrap();
    assert_eq!(home.command()[home.command().len() - 2], "mine.jar");
    home.change(to_version("1.21.4")).await.unwrap();
    assert_eq!(server.core().unwrap(), CoreChoice::custom("mine.jar"));

    std::fs::remove_file(server.dir.join("server.jar")).unwrap();
    home.change(change(ServerCore::Paper)).await.unwrap();
    assert_eq!(std::fs::read(server.dir.join("mine.jar")).unwrap(), jar);
    let stored = std::fs::read_to_string(server.dir.join("rml-server.json")).unwrap();
    assert!(!stored.contains("\"jar\""), "{stored}");
    // What rmlib put there goes
    home.change(to_custom("mine.jar")).await.unwrap();
    assert!(!server.dir.join("server.jar").exists());
}
