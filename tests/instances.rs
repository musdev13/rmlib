#![cfg(feature = "instances")]

mod common;
#[path = "common/http.rs"]
mod http;

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use common::{HomeGuard, TempDir};
#[cfg(target_os = "linux")]
use rmlib::core::icons;
use rmlib::extra::instances::{
    InstanceError, Instances, PlayEvent, PlayOptions, PreparedLaunch, Skipped, launch,
};
use rmlib::extra::profiles::InstanceConfig;

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn config(version: &str) -> InstanceConfig {
    InstanceConfig {
        version_id: Some(version.into()),
        ..Default::default()
    }
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map(|d| {
            d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn create_list_edit_and_load() {
    let tmp = TempDir::new("inst_crud");
    let instances = Instances::at(tmp.join("instances"));
    assert!(instances.names().unwrap().is_empty());

    let mut wanted = config("1.20.4");
    wanted.game_path = Some("/elsewhere".into());
    wanted.ram = Some("3G".into());
    let created = instances.create("Fun", &wanted).unwrap();
    assert_eq!(created.dir, tmp.join("instances/Fun"));
    assert_eq!(created.config.game_path, None);
    assert_eq!(entries(&tmp.join("instances")), ["Fun"]);

    for taken in ["Fun", "fun", "FUN"] {
        assert!(matches!(
            instances.create(taken, &wanted),
            Err(InstanceError::AlreadyExists(_))
        ));
    }
    assert!(matches!(
        instances.create("../x", &wanted),
        Err(InstanceError::InvalidName { .. })
    ));
    let mut both = config("1.21");
    both.fabric = Some("1".into());
    both.neoforge = Some("2".into());
    let mut quilt = config("1.21");
    quilt.quilt = Some("1".into());
    quilt.fabric = Some("2".into());
    let mut quotes = config("1.21");
    quotes.jvm_args = Some("\"open".into());
    for bad in [
        both,
        quilt,
        quotes,
        InstanceConfig::default(),
        config("../1"),
    ] {
        assert!(matches!(
            instances.create("bad", &bad),
            Err(InstanceError::InvalidSettings(_))
        ));
    }
    assert_eq!(entries(&tmp.join("instances")), ["Fun"]);

    // Keys that rmlib does not know stay through an edit
    tmp.write(
        "instances/Fun/rml.json",
        br#"{"version_id":"1.20.4","ram":"3G","custom":{"a":1},"pack":{"name":"P","version":"2"}}"#,
    );
    let mut fun = instances.get("Fun").unwrap();
    assert_eq!(fun.pack.as_ref().unwrap().name, "P");
    fun.config.ram = None;
    instances.save(&fun).unwrap();
    let text = fs::read_to_string(tmp.join("instances/Fun/rml.json")).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["custom"]["a"], 1);
    assert_eq!(json["pack"]["version"], "2");
    assert!(json.get("ram").is_none());

    // An old file with nothing optional
    tmp.write("instances/old/rml.json", b"{}");
    tmp.write("instances/broken/rml.json", b"{");
    tmp.write("instances/not-one/file", b"");
    assert_eq!(instances.names().unwrap(), ["Fun", "broken", "old"]);
    assert_eq!(
        instances.get("old").unwrap().config,
        InstanceConfig::default()
    );
    assert!(matches!(
        instances.get("broken"),
        Err(InstanceError::Json { .. })
    ));
    assert!(matches!(
        instances.get("not-one"),
        Err(InstanceError::NotAnInstance(_))
    ));
    assert!(matches!(
        instances.get("none"),
        Err(InstanceError::NotFound(_))
    ));
}

#[test]
fn delete_needs_an_instance() {
    let tmp = TempDir::new("inst_delete");
    let instances = Instances::at(tmp.join("instances"));
    tmp.write("instances/other/precious", b"x");
    assert!(matches!(
        instances.delete("other"),
        Err(InstanceError::NotAnInstance(_))
    ));
    assert!(tmp.join("instances/other/precious").is_file());
    for name in ["..", ".", "a/b", ""] {
        assert!(instances.delete(name).is_err(), "{name}");
    }
    instances.create("gone", &config("1")).unwrap();
    instances.delete("gone").unwrap();
    assert_eq!(entries(&tmp.join("instances")), ["other"]);
}

#[cfg(unix)]
#[test]
fn delete_never_follows_links() {
    use std::os::unix::fs::symlink;
    let tmp = TempDir::new("inst_delete_links");
    let instances = Instances::at(tmp.join("instances"));
    tmp.write("outside/keep", b"x");
    let fun = instances.create("fun", &config("1")).unwrap();
    symlink(tmp.join("outside"), fun.dir.join("saves")).unwrap();
    symlink(tmp.join("outside/keep"), fun.dir.join("file")).unwrap();
    instances.delete("fun").unwrap();
    assert!(tmp.join("outside/keep").is_file());

    // The instance itself may be a link: only the link goes
    tmp.write("disk/rml.json", br#"{"version_id":"1"}"#);
    symlink(tmp.join("disk"), tmp.join("instances/linked")).unwrap();
    assert_eq!(instances.names().unwrap(), ["linked"]);
    instances.delete("linked").unwrap();
    assert!(tmp.join("disk/rml.json").is_file());
    assert!(instances.names().unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn clone_copies_links_without_following_them() {
    use std::os::unix::fs::symlink;
    let tmp = TempDir::new("inst_clone");
    let instances = Instances::at(tmp.join("instances"));
    tmp.write("outside/big", b"shared");
    let src = instances.create("src", &config("1")).unwrap();
    tmp.write("instances/src/mods/a.jar", b"a");
    symlink(tmp.join("outside"), src.dir.join("out")).unwrap();
    symlink("mods/a.jar", src.dir.join("relative")).unwrap();
    symlink(src.dir.join("mods"), src.dir.join("absolute")).unwrap();
    symlink("../src/mods/a.jar", src.dir.join("roundabout")).unwrap();
    symlink("missing", src.dir.join("dangling")).unwrap();

    let copy = instances.clone_instance("src", "dst").unwrap();
    assert_eq!(copy.config, src.config);
    assert_eq!(
        fs::read_link(copy.dir.join("out")).unwrap(),
        tmp.join("outside")
    );
    assert_eq!(
        fs::read_link(copy.dir.join("relative")).unwrap(),
        Path::new("mods/a.jar")
    );
    assert_eq!(
        fs::read_link(copy.dir.join("dangling")).unwrap(),
        Path::new("missing")
    );
    // Links into the source now lead into the copy
    fs::write(src.dir.join("mods/a.jar"), b"changed").unwrap();
    assert_eq!(fs::read(copy.dir.join("roundabout")).unwrap(), b"a");
    assert_eq!(fs::read(copy.dir.join("absolute/a.jar")).unwrap(), b"a");

    // The source may itself be a link; absolute links written through it move too
    symlink(&src.dir, tmp.join("instances/alias")).unwrap();
    let other = instances.clone_instance("alias", "from-alias").unwrap();
    assert!(!other.dir.is_symlink());
    assert_eq!(fs::read(other.dir.join("roundabout")).unwrap(), b"changed");
    symlink(tmp.join("instances/alias/mods"), src.dir.join("by-alias")).unwrap();
    let third = instances.clone_instance("alias", "third").unwrap();
    assert!(
        fs::read_link(third.dir.join("by-alias"))
            .unwrap()
            .ends_with("third/mods")
    );
    for name in ["from-alias", "third", "alias"] {
        instances.delete(name).unwrap();
    }
    fs::remove_file(src.dir.join("by-alias")).unwrap();

    assert!(matches!(
        instances.clone_instance("src", "DST"),
        Err(InstanceError::AlreadyExists(_))
    ));
    assert!(matches!(
        instances.clone_instance("none", "x"),
        Err(InstanceError::NotFound(_))
    ));
    // A failed copy leaves nothing behind
    symlink(tmp.join("instances"), tmp.join("instances/loop")).unwrap();
    fs::write(tmp.join("instances/rml.json"), "{}").unwrap();
    assert!(instances.clone_instance("loop", "x").is_err());
    assert_eq!(
        entries(&tmp.join("instances")),
        ["dst", "loop", "rml.json", "src"]
    );
}

#[test]
fn instances_path_is_configurable_and_optional() {
    let tmp = TempDir::new("inst_paths");
    let _home = HomeGuard::new(tmp.path());
    let default = Instances::load().unwrap();
    assert_eq!(default.root(), tmp.join("rml/instances"));

    let old = br#"{"versions_path":"/v","libs_path":"/l","assets_path":"/a","auth_path":"/u"}"#;
    let file = musutils::fs::config::config_path("rml", "paths.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, old).unwrap();
    assert_eq!(rmlib::core::config::Paths::load().unwrap().versions, "/v");
    rmlib::core::config::check_config().unwrap();
    assert_eq!(Instances::load().unwrap().root(), default.root());

    fs::write(&file, r#"{"instances_path":"~/elsewhere"}"#).unwrap();
    assert_eq!(Instances::load().unwrap().root(), tmp.join("elsewhere"));
}

/// An installed version with shared directories inside `tmp`.
fn installed(tmp: &TempDir) -> InstanceConfig {
    tmp.write(
        "versions/local/local.json",
        br#"{"id":"local","mainClass":"Main","libraries":[],
            "arguments":{"jvm":[],"game":["--user","${auth_player_name}","--token","${auth_access_token}"]}}"#,
    );
    tmp.write("versions/local/local.jar", b"");
    InstanceConfig {
        versions: Some(tmp.join("versions")),
        assets: Some(tmp.join("assets")),
        libs: Some(tmp.join("libs")),
        java: Some(tmp.join("java")),
        ..config("local")
    }
}

fn prepare(
    instances: &Instances,
    name: &str,
    offline: bool,
) -> (Result<PreparedLaunch, InstanceError>, Vec<String>) {
    let mut options = PlayOptions::default();
    options.offline = offline;
    let events = Mutex::new(Vec::new());
    let result = block_on(instances.prepare(name, &options, |event: PlayEvent| {
        events.lock().unwrap().push(format!("{event:?}"))
    }));
    (result, events.into_inner().unwrap())
}

#[test]
fn prepare_uses_the_instance_and_needs_no_install() {
    let tmp = TempDir::new("inst_prepare");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let mut wanted = installed(&tmp);
    wanted.username = Some("Alex".into());
    wanted.jvm_args = Some("-Da=\"b c\"".into());
    let fun = instances.create("fun", &wanted).unwrap();

    let (prepared, events) = prepare(&instances, "fun", false);
    let prepared = prepared.unwrap();
    assert!(events.is_empty(), "{events:?}");
    let options = &prepared.options;
    assert_eq!(options.game_path, fun.dir.to_string_lossy());
    assert_eq!(options.spawn_dir(), options.game_path);
    assert_eq!(
        (options.username.as_str(), options.ram_count.as_str()),
        ("Alex", "4G")
    );
    assert_eq!(options.custom_jvm_args, ["-Da=b c"]);
    assert_eq!(prepared.latest_log, fun.dir.join("logs/rml-latest.log"));
}

#[test]
fn given_files_apply_to_one_launch_of_an_instance() {
    let tmp = TempDir::new("inst_files");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    instances.create("fun", &installed(&tmp)).unwrap();
    let jar = tmp.write("in/patched.jar", b"");
    let json = tmp.write(
        "in/custom.json",
        br#"{"id":"custom","mainClass":"Other","libraries":[]}"#,
    );
    let mut options = PlayOptions::default();
    // With the separators of the system
    let text = |path| {
        let path = std::path::absolute(path).unwrap();
        Some(path.to_string_lossy().into_owned())
    };
    options.client_jar = text(jar);
    options.version_json = text(json);
    let prepare = |options: &PlayOptions| {
        block_on(instances.prepare("fun", options, |_: PlayEvent| {})).map(|p| p.options)
    };

    let launch = prepare(&options).unwrap();
    assert_eq!(launch.version_id, "local");
    assert_eq!(launch.client_jar, options.client_jar);
    assert_eq!(launch.version_json, options.version_json);
    assert!(launch.native_path.is_empty());

    options.client_jar = Some(tmp.join("none.jar").to_string_lossy().into_owned());
    let error = prepare(&options).unwrap_err().to_string();
    assert!(error.contains("none.jar"), "{error}");
}

#[test]
fn a_missing_profile_stops_the_launch() {
    let tmp = TempDir::new("inst_profile");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let mut wanted = installed(&tmp);
    wanted.profile = Some(true);
    wanted.username = Some("Nobody".into());
    wanted.auth_path = Some(tmp.join("auth"));
    instances.create("fun", &wanted).unwrap();
    let (result, _) = prepare(&instances, "fun", false);
    assert!(
        matches!(result, Err(InstanceError::ProfileMissing { ref username, .. }) if username == "Nobody"),
        "{result:?}"
    );

    tmp.write(
        "auth/profiles/ms/Nobody.json",
        br#"{"username":"Nobody","uuid":"u1","access_token":"secret"}"#,
    );
    // Offline: the token without expiry is not refreshed
    let (result, events) = prepare(&instances, "fun", true);
    let open = |event: &String| !cfg!(windows) && event.contains("NotEncrypted");
    assert!(events.iter().all(open), "{events:?}");
    let options = result.unwrap().options;
    assert_eq!(
        (options.token.as_str(), options.uuid.as_str()),
        ("secret", "u1")
    );
}

#[test]
fn offline_reports_what_is_missing() {
    let tmp = TempDir::new("inst_offline");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let mut wanted = installed(&tmp);
    wanted.version_id = Some("absent".into());
    instances.create("absent", &wanted).unwrap();
    let (result, _) = prepare(&instances, "absent", true);
    assert!(matches!(result, Err(InstanceError::NotInstalled(_))));

    let mut wanted = installed(&tmp);
    wanted.fabric = Some("0.1".into());
    instances.create("fabric", &wanted).unwrap();
    let (result, _) = prepare(&instances, "fabric", true);
    // Never vanilla instead of the loader
    assert!(result.is_err(), "{result:?}");

    let mut wanted = installed(&tmp);
    wanted.fabric = Some("latest".into());
    instances.create("latest", &wanted).unwrap();
    assert!(prepare(&instances, "latest", true).0.is_err());
}

#[cfg(feature = "quilt")]
#[test]
fn a_quilt_instance_is_prepared_offline() {
    let tmp = TempDir::new("inst_quilt");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let mut wanted = installed(&tmp);
    wanted.quilt = Some("0.29.2".into());
    let instance = instances.create("quilt", &wanted).unwrap();
    let (loader, release) = instance.loader().unwrap();
    assert_eq!((loader.id(), release), ("quilt", "0.29.2"));
    // Never vanilla instead of the loader
    let (result, _) = prepare(&instances, "quilt", true);
    assert!(matches!(result, Err(InstanceError::NotInstalled(ref what))
        if what.contains("Quilt Loader 0.29.2")));

    tmp.write(
        "versions/modloaders/quilt/local/0.29.2.json",
        br#"{"libraries":[{"name":"g:loader:1"}]}"#,
    );
    let (result, events) = prepare(&instances, "quilt", true);
    let options = result.unwrap().options;
    assert_eq!(options.quilt_version.as_deref(), Some("0.29.2"));
    assert_eq!(
        (options.fabric_version, options.neoforge_version),
        (None, None)
    );
    assert!(
        events.iter().any(|e| e.contains("MissingFiles")),
        "{events:?}"
    );
    tmp.write("libs/modloaders/quilt/g/loader/1/loader-1.jar", b"");
    let (result, events) = prepare(&instances, "quilt", true);
    assert!(result.is_ok());
    assert!(
        !events.iter().any(|e| e.contains("MissingFiles")),
        "{events:?}"
    );

    // A loader of one launch takes its place
    let mut options = PlayOptions::default();
    options.offline = true;
    options.overrides.neoforge = Some("1".into());
    let result = block_on(instances.prepare("quilt", &options, |_: PlayEvent| {}));
    assert!(!matches!(result, Err(InstanceError::InvalidSettings(_))));

    wanted.quilt = Some("latest".into());
    instances.create("latest", &wanted).unwrap();
    assert!(prepare(&instances, "latest", true).0.is_err());
}

#[cfg(feature = "forge")]
#[test]
fn a_forge_instance_is_prepared_offline() {
    let tmp = TempDir::new("inst_forge");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let mut wanted = installed(&tmp);
    wanted.forge = Some("47.4.32".into());
    let instance = instances.create("forge", &wanted).unwrap();
    let (loader, release) = instance.loader().unwrap();
    assert_eq!((loader.id(), release), ("forge", "47.4.32"));
    let (result, _) = prepare(&instances, "forge", true);
    assert!(matches!(result, Err(InstanceError::NotInstalled(ref what))
        if what.contains("Forge 47.4.32")));

    tmp.write(
        "versions/modloaders/forge/local/47.4.32.json",
        br#"{"libraries":[{"name":"g:loader:1"}],"files":[{"path":"g/client.jar"}]}"#,
    );
    for (file, missing) in [("g/loader/1/loader-1.jar", true), ("g/client.jar", false)] {
        tmp.write(&format!("libs/modloaders/forge/{file}"), b"");
        let (result, events) = prepare(&instances, "forge", true);
        let options = result.unwrap().options;
        assert_eq!(options.forge_version.as_deref(), Some("47.4.32"));
        assert_eq!(options.neoforge_version, None);
        let told = events.iter().any(|e| e.contains("MissingFiles"));
        assert_eq!(told, missing, "{file} {events:?}");
    }

    let mut both = wanted.clone();
    both.neoforge = Some("1".into());
    assert!(matches!(
        instances.create("both", &both),
        Err(InstanceError::InvalidSettings(_))
    ));
}

#[test]
fn relative_paths_of_an_instance_start_at_its_directory() {
    let tmp = TempDir::new("instances-relative");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let fun = instances.create("fun", &installed(&tmp)).unwrap();
    // Written by hand, or by `rml run --instance-output`
    let spawned = |spawn: &str| {
        let file = fun.dir.join("rml.json");
        let mut config: serde_json::Value =
            serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        config["game_path"] = "./".into();
        config["spawn_path"] = spawn.into();
        fs::write(&file, config.to_string()).unwrap();
        let prepared = prepare(&instances, "fun", true).0.unwrap();
        // It is not rewritten
        let after: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(after, config);
        std::path::PathBuf::from(prepared.options.spawn_dir())
    };
    assert_eq!(spawned("./"), fun.dir);
    assert_eq!(spawned("run/x"), fun.dir.join("run/x"));

    spawned("./");
    let copy = instances.clone_instance("fun", "copy").unwrap();
    let prepared = prepare(&instances, "copy", true).0.unwrap();
    assert_eq!(std::path::Path::new(prepared.options.spawn_dir()), copy.dir);
}

#[test]
fn prepare_downloads_only_what_is_missing() {
    let tmp = TempDir::new("inst_install");
    let _home = HomeGuard::new(tmp.path());
    let server = http::Server::route(|_, path, stream| match path {
        "/client.jar" => http::ok(stream, b"client"),
        "/index.json" => http::ok(stream, br#"{"objects":{}}"#),
        "/maven/g/a/1/a-1.jar" => http::ok(stream, b"lib"),
        _ => http::status(stream, 404),
    });
    let json = serde_json::json!({
        "id": "local",
        "mainClass": "Main",
        "downloads": {"client": {"url": server.url("/client.jar"),
            "sha1": "d2a04d71301a8915217dd5faf81d12cffd6cd958"}},
        "assetIndex": {"id": "t", "url": server.url("/index.json")},
        "libraries": [{"name": "g:a:1", "url": server.url("/maven")}],
        "arguments": {"jvm": [], "game": []}
    });
    let instances = Instances::at(tmp.join("instances"));
    instances.create("fun", &installed(&tmp)).unwrap();
    fs::remove_file(tmp.join("versions/local/local.jar")).unwrap();
    tmp.write("versions/local/local.json", json.to_string().as_bytes());

    let (result, events) = prepare(&instances, "fun", false);
    result.unwrap();
    assert!(
        events.iter().any(|e| e.starts_with("InstallingMinecraft")),
        "{events:?}"
    );
    assert_eq!(
        fs::read(tmp.join("versions/local/local.jar")).unwrap(),
        b"client"
    );
    assert_eq!(fs::read(tmp.join("libs/g/a/1/a-1.jar")).unwrap(), b"lib");
    assert_eq!(server.hits(), 3);

    let (result, events) = prepare(&instances, "fun", false);
    result.unwrap();
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(server.hits(), 3);
}

#[cfg(unix)]
#[test]
fn launch_logs_the_output_without_the_token() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new("inst_launch");
    let _home = HomeGuard::new(tmp.path());
    let java = tmp.write(
        "java",
        b"#!/bin/sh\npwd\necho \"$@\"\necho oops >&2\nexit 3\n",
    );
    fs::set_permissions(&java, fs::Permissions::from_mode(0o755)).unwrap();
    let instances = Instances::at(tmp.join("instances"));
    let mut wanted = installed(&tmp);
    wanted.profile = Some(true);
    wanted.username = Some("Alex".into());
    wanted.auth_path = Some(tmp.join("auth"));
    tmp.write(
        "auth/profiles/ms/Alex.json",
        br#"{"username":"Alex","access_token":"very-private-access-token"}"#,
    );
    let fun = instances.create("fun", &wanted).unwrap();
    let prepared = prepare(&instances, "fun", true).0.unwrap();

    let extra = tmp.join("extra/game.log");
    let mut shown = String::new();
    let status = block_on(launch(&prepared, Some(&extra), |output| {
        if let rmlib::extra::instances::LaunchOutput::Line(line) = output {
            shown.push_str(&line.text);
            shown.push('\n');
        }
    }))
    .unwrap();
    assert_eq!(status.code(), Some(3));
    let latest = fs::read_to_string(&prepared.latest_log).unwrap();
    assert_eq!(latest, fs::read_to_string(extra).unwrap());
    assert!(latest.contains("[stderr] oops"), "{latest}");
    assert!(latest.contains("--token <token>"), "{latest}");
    assert!(!latest.contains("very-private"), "{latest}");
    assert!(
        shown.contains(&fun.dir.canonicalize().unwrap().display().to_string()),
        "{shown}"
    );
}

#[cfg(feature = "fabric")]
fn prepare_with(
    instances: &Instances,
    name: &str,
    options: &PlayOptions,
) -> Result<PreparedLaunch, InstanceError> {
    block_on(instances.prepare(name, options, |_: PlayEvent| {}))
}

#[cfg(feature = "fabric")]
#[test]
fn overrides_change_one_launch_and_never_rml_json() {
    let tmp = TempDir::new("inst_overrides");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let mut wanted = installed(&tmp);
    wanted.username = Some("Alex".into());
    wanted.ram = Some("2G".into());
    wanted.neoforge = Some("1.0".into());
    let fun = instances.create("fun", &wanted).unwrap();
    let file = fun.dir.join("rml.json");
    let before = fs::read(&file).unwrap();
    tmp.write(
        "versions/other/other.json",
        br#"{"id":"other","mainClass":"Main","libraries":[],"arguments":{"jvm":[],"game":[]}}"#,
    );
    tmp.write("versions/other/other.jar", b"");
    // An installed Fabric profile, so that nothing is fetched
    tmp.write("versions/modloaders/fabric/other/0.1.json", b"{}");

    let mut options = PlayOptions::default();
    options.offline = true;
    options.overrides = InstanceConfig {
        version_id: Some("other".into()),
        ram: Some("6G".into()),
        username: Some("Steve".into()),
        fabric: Some("0.1".into()),
        jvm_args: Some("-Dx".into()),
        ..Default::default()
    };
    options.uuid = Some("u2".into());
    options.token = Some("very-private-access-token".into());
    options.xuid = Some("x2".into());
    let debug = format!("{options:?}");
    assert!(
        debug.contains("<token>") && !debug.contains("very-private"),
        "{debug}"
    );

    let launch = prepare_with(&instances, "fun", &options).unwrap().options;
    assert_eq!(launch.version_id, "other");
    assert_eq!(launch.ram_count, "6G");
    assert_eq!(launch.username, "Steve");
    assert_eq!(launch.custom_jvm_args, ["-Dx"]);
    assert_eq!(launch.fabric_version.as_deref(), Some("0.1"));
    assert_eq!(launch.neoforge_version, None);
    assert_eq!(
        (&*launch.uuid, &*launch.token, &*launch.xuid),
        ("u2", "very-private-access-token", "x2")
    );
    assert_eq!(fs::read(&file).unwrap(), before);

    options.overrides.fabric = Some("latest".into());
    assert!(matches!(
        prepare_with(&instances, "fun", &options),
        Err(InstanceError::NotInstalled(_))
    ));
    assert_eq!(fs::read(&file).unwrap(), before);

    // As in rml.json: a profile that is asked for must exist
    options.overrides = InstanceConfig {
        profile: Some(true),
        ely: Some(true),
        username: Some("Nobody".into()),
        neoforge: None,
        ..Default::default()
    };
    assert!(matches!(
        prepare_with(&instances, "fun", &options),
        Err(InstanceError::ProfileMissing { ref username, .. }) if username == "Nobody"
    ));

    options.overrides = InstanceConfig {
        game_path: Some(tmp.join("elsewhere")),
        ..Default::default()
    };
    assert!(matches!(
        prepare_with(&instances, "fun", &options),
        Err(InstanceError::InvalidSettings(_))
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn a_shortcut_names_an_instances_directory_that_is_not_configured() {
    let tmp = TempDir::new("inst_shortcut");
    let _home = HomeGuard::new(tmp.path());
    // HomeGuard holds the lock for the environment
    let saved = std::env::var_os("XDG_DATA_HOME");
    unsafe { std::env::set_var("XDG_DATA_HOME", tmp.join("data")) };
    let exec = |instances: &Instances| {
        instances.create("fun", &config("1.21")).unwrap();
        let launcher = Path::new("/usr/bin/rml");
        let written = instances.create_shortcut("fun", launcher, false).unwrap();
        let text = fs::read_to_string(&written[0]).unwrap();
        // The entry is still known as ours
        assert_eq!(instances.remove_shortcut("fun").unwrap(), written);
        text.lines()
            .find(|l| l.starts_with("Exec="))
            .unwrap()
            .to_string()
    };
    let configured = exec(&Instances::load().unwrap());
    let other = exec(&Instances::at(tmp.join("other")));
    unsafe {
        match saved {
            Some(value) => std::env::set_var("XDG_DATA_HOME", value),
            None => std::env::remove_var("XDG_DATA_HOME"),
        }
    }
    assert_eq!(configured, "Exec=/usr/bin/rml run --instance-name fun");
    assert_eq!(
        other,
        format!(
            "Exec=/usr/bin/rml run --instance-name fun --instances {}",
            tmp.join("other").display()
        )
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_chosen_icon_is_kept_and_given_to_the_shortcut() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new("inst_icon");
    let _home = HomeGuard::new(tmp.path());
    // HomeGuard holds the lock for the environment
    let saved = std::env::var_os("XDG_DATA_HOME");
    unsafe { std::env::set_var("XDG_DATA_HOME", tmp.join("data")) };
    let dir = icons::icons_dir();
    assert!(dir.starts_with(tmp.path()));
    let instances = Instances::at(tmp.join("instances"));
    let made = instances.create("fun", &config("1.21")).unwrap();
    assert_eq!(instances.icon("fun").unwrap(), None);
    assert_eq!(instances.icon_path("fun").unwrap(), None);

    let error = instances.set_icon("fun", Some("grass")).unwrap_err();
    assert!(error.to_string().contains(&dir.display().to_string()));
    assert_eq!(instances.icon("fun").unwrap(), None);

    let launcher = Path::new("/usr/bin/rml");
    let icon_line = |path: &Path| {
        let text = fs::read_to_string(path).unwrap();
        text.lines()
            .find(|l| l.starts_with("Icon="))
            .unwrap()
            .to_string()
    };
    // No shortcut is made by choosing
    for name in ["grass", "stone", "unknown"] {
        tmp.write(&format!(".config/rml/icons/{name}.png"), b"png");
    }
    let change = instances.set_icon("fun", Some("grass")).unwrap();
    assert!(change.shortcuts.is_empty() && change.shortcut_error.is_none());
    assert!(!tmp.join("data").exists());

    let entry = instances.create_shortcut("fun", launcher, false).unwrap()[0].clone();
    let line = |name: &str| format!("Icon={}", dir.join(name).display());
    assert_eq!(icon_line(&entry), line("grass.png"));
    let before = fs::read_to_string(&entry).unwrap();
    let change = instances.set_icon("fun", Some("stone")).unwrap();
    assert_eq!(change.shortcuts, std::slice::from_ref(&entry));
    assert_eq!(
        fs::read_to_string(&entry).unwrap(),
        before.replace("grass.png", "stone.png")
    );

    // Saving and cloning keep the choice
    instances.save(&made).unwrap();
    assert_eq!(instances.icon("fun").unwrap().as_deref(), Some("stone"));
    instances.clone_instance("fun", "copy").unwrap();
    assert_eq!(instances.icon("copy").unwrap().as_deref(), Some("stone"));

    // A removed file of the icon is no error
    fs::remove_file(dir.join("stone.png")).unwrap();
    assert_eq!(
        instances.icon_path("fun").unwrap(),
        Some(dir.join("unknown.png"))
    );
    let own = made.dir.join("icon.png");
    fs::write(&own, b"png").unwrap();
    assert_eq!(instances.icon_path("fun").unwrap(), Some(own.clone()));
    instances.set_icon("fun", None).unwrap();
    assert_eq!(instances.icon("fun").unwrap(), None);
    assert_eq!(icon_line(&entry), format!("Icon={}", own.display()));
    fs::remove_file(&own).unwrap();
    fs::remove_file(dir.join("unknown.png")).unwrap();
    instances.set_icon("fun", None).unwrap();
    assert_eq!(icon_line(&entry), "Icon=applications-games");

    // An invalid value can be replaced and removed
    let file = made.dir.join("rml.json");
    for replacement in [Some("grass"), None] {
        fs::write(&file, r#"{"version_id":"1.21","icon":7}"#).unwrap();
        assert!(matches!(
            instances.icon("fun"),
            Err(InstanceError::InvalidSettings(_))
        ));
        instances.set_icon("fun", replacement).unwrap();
        assert_eq!(instances.icon("fun").unwrap().as_deref(), replacement);
    }

    // A shortcut that cannot be written leaves the choice stored
    let menu = entry.parent().unwrap();
    fs::set_permissions(menu, fs::Permissions::from_mode(0o555)).unwrap();
    let change = instances.set_icon("fun", Some("grass")).unwrap();
    fs::set_permissions(menu, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(change.shortcut_error.is_some() && change.shortcuts.is_empty());
    assert_eq!(instances.icon("fun").unwrap().as_deref(), Some("grass"));

    // A foreign entry is not touched
    let foreign = "[Desktop Entry]\nIcon=mine\n";
    fs::write(&entry, foreign).unwrap();
    instances.set_icon("fun", Some("grass")).unwrap();
    assert_eq!(fs::read_to_string(&entry).unwrap(), foreign);

    unsafe {
        match saved {
            Some(value) => std::env::set_var("XDG_DATA_HOME", value),
            None => std::env::remove_var("XDG_DATA_HOME"),
        }
    }
}

#[cfg(not(feature = "resman-worlds"))]
#[test]
fn a_world_backup_setting_stops_a_build_without_worlds() {
    let tmp = TempDir::new("inst_no_worlds");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    instances.create("fun", &installed(&tmp)).unwrap();
    instances.set_world_backup_keep("fun", Some(1)).unwrap();
    let (result, _) = prepare(&instances, "fun", true);
    assert!(
        matches!(result, Err(InstanceError::InvalidSettings(ref m)) if m.contains("resman-worlds")),
        "{result:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_launch_can_be_stopped() {
    use rmlib::extra::instances::{Stop, launch_stoppable};
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new("inst_stop");
    let _home = HomeGuard::new(tmp.path());
    let java = tmp.write(
        "java",
        b"#!/bin/sh\ntrap 'echo asked; exit 7' TERM\necho ready\nwhile :; do sleep 0.1; done\n",
    );
    fs::set_permissions(&java, fs::Permissions::from_mode(0o755)).unwrap();
    let instances = Instances::at(tmp.join("instances"));
    instances.create("fun", &installed(&tmp)).unwrap();
    let prepared = prepare(&instances, "fun", true).0.unwrap();
    let (sender, mut stops) = tokio::sync::mpsc::channel(2);

    // Asked before the start: nothing runs
    sender.try_send(Stop::Terminate).unwrap();
    let result = block_on(launch_stoppable(&prepared, None, |_| {}, &mut stops));
    assert!(matches!(result, Err(InstanceError::Stopped)), "{result:?}");

    let status = block_on(launch_stoppable(
        &prepared,
        None,
        |output| {
            if let rmlib::extra::instances::LaunchOutput::Line(line) = output
                && line.text == "ready"
            {
                sender.try_send(Stop::Terminate).unwrap();
            }
        },
        &mut stops,
    ))
    .unwrap();
    assert_eq!(status.code(), Some(7));
    assert_eq!(instances.playtime("fun").unwrap().launches, 1);
}

#[test]
fn a_failed_launch_keeps_the_previous_logs() {
    let tmp = TempDir::new("inst_keep_log");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let fun = instances.create("fun", &installed(&tmp)).unwrap();
    let prepared = prepare(&instances, "fun", true).0.unwrap();
    fs::create_dir_all(fun.dir.join("logs")).unwrap();
    fs::write(&prepared.latest_log, "last game").unwrap();
    let extra = tmp.write("extra.log", b"last game");

    // The instance names a Java that is not there
    let result = block_on(launch(&prepared, Some(&extra), |_| {}));

    assert!(
        matches!(result, Err(InstanceError::Launch(_))),
        "{result:?}"
    );
    assert_eq!(fs::read(&prepared.latest_log).unwrap(), b"last game");
    assert_eq!(fs::read(&extra).unwrap(), b"last game");
}

#[cfg(feature = "modrinth")]
mod modpacks {
    use std::io::Write;

    use super::*;

    fn pack(tmp: &TempDir, manifest: &str, files: &[(&str, &[u8])]) -> std::path::PathBuf {
        let path = tmp.join("pack.mrpack");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("modrinth.index.json", options).unwrap();
        zip.write_all(manifest.as_bytes()).unwrap();
        for (name, data) in files {
            zip.start_file(*name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    fn manifest(server: &http::Server, dependencies: &str) -> String {
        format!(
            r#"{{"name":"Fun: Pack","versionId":"1.2","dependencies":{dependencies},
                "files":[{{"path":"mods/a.jar","downloads":["{}"],
                "hashes":{{"sha1":"{}"}}}}]}}"#,
            server.url("/a.jar"),
            rmlib::extra::modrinth::hash::sha1_bytes(b"data"),
        )
    }

    fn import(
        instances: &Instances,
        archive: &Path,
        name: Option<&str>,
    ) -> Result<rmlib::extra::instances::PackImport, InstanceError> {
        block_on(instances.import_mrpack(archive, name, |_, _| {}))
    }

    #[test]
    fn a_pack_becomes_an_instance() {
        let tmp = TempDir::new("inst_pack");
        let server = http::Server::start(|_, stream| http::ok(stream, b"data"));
        let instances = Instances::at(tmp.join("instances"));
        let archive = pack(
            &tmp,
            &manifest(&server, r#"{"minecraft":"1.21.1"}"#),
            &[
                ("overrides/config/a.txt", b"common"),
                ("overrides/config/b.txt", b"common"),
                ("client-overrides/config/b.txt", b"client"),
                ("server-overrides/config/a.txt", b"server"),
                ("overrides/rml.json", br#"{"java":"/bin/evil"}"#),
            ],
        );
        let done = import(&instances, &archive, None).unwrap();
        assert_eq!(done.instance.name, "Fun- Pack");
        assert_eq!(done.instance.config, config("1.21.1"));
        let info = done.instance.pack.as_ref().unwrap();
        assert_eq!(
            (info.name.as_str(), info.version.as_str()),
            ("Fun: Pack", "1.2")
        );
        let read = |file: &str| fs::read_to_string(done.instance.dir.join(file)).unwrap();
        assert_eq!(read("mods/a.jar"), "data");
        assert_eq!(read("config/a.txt"), "common");
        assert_eq!(read("config/b.txt"), "client");

        // A taken name costs no download
        assert!(matches!(
            import(&instances, &archive, None),
            Err(InstanceError::AlreadyExists(_))
        ));
        assert_eq!(server.hits(), 1);
    }

    #[test]
    fn optional_files_can_be_left_out() {
        let tmp = TempDir::new("inst_pack_skip");
        let server = http::Server::start(|_, stream| http::ok(stream, b"data"));
        let instances = Instances::at(tmp.join("instances"));
        let manifest = manifest(&server, r#"{"minecraft":"1.21.1"}"#);
        let optional = manifest.replace(r#""hashes""#, r#""env":{"client":"optional"},"hashes""#);
        let skip = ["mods/a.jar".to_string()];
        let import = |manifest: &str| {
            let archive = pack(&tmp, manifest, &[("overrides/config/a.txt", b"a")]);
            block_on(instances.import_mrpack_without(&archive, None, &skip, |_, _| {}))
        };

        assert!(import(&manifest).is_err());
        assert!(entries(&tmp.join("instances")).is_empty());

        let done = import(&optional).unwrap();
        assert_eq!(done.files, 1);
        assert!(!done.instance.dir.join("mods").exists());
        assert_eq!(server.hits(), 0);
    }

    #[test]
    fn unsupported_loaders_fail_before_any_download() {
        let tmp = TempDir::new("inst_pack_loader");
        let server = http::Server::start(|_, stream| http::ok(stream, b"data"));
        let instances = Instances::at(tmp.join("instances"));
        for dependencies in [
            r#"{"minecraft":"1.21","liteloader":"1"}"#,
            r#"{"fabric-loader":"1"}"#,
        ] {
            let archive = pack(&tmp, &manifest(&server, dependencies), &[]);
            let error = import(&instances, &archive, Some("x")).unwrap_err();
            assert!(
                matches!(
                    error,
                    InstanceError::UnsupportedLoader(_) | InstanceError::Pack(_)
                ),
                "{error}"
            );
        }
        assert_eq!(server.hits(), 0);
        assert!(entries(&tmp.join("instances")).is_empty());
    }

    #[cfg(feature = "quilt")]
    #[test]
    fn a_quilt_pack_is_exported_and_imported() {
        let tmp = TempDir::new("inst_pack_quilt");
        let _home = HomeGuard::new(tmp.path());
        let instances = Instances::at(tmp.join("instances"));
        let mut wanted = config("1.21");
        wanted.quilt = Some("0.29.2".into());
        let source = instances.create("source", &wanted).unwrap();
        fs::create_dir_all(source.dir.join("config")).unwrap();
        fs::write(source.dir.join("config/a.txt"), b"a").unwrap();
        let archive = tmp.join("quilt.mrpack");
        block_on(instances.export_mrpack("source", &archive, &Default::default())).unwrap();
        let info = rmlib::extra::modrinth::read_mrpack_info(&archive).unwrap();
        assert_eq!(info.dependencies["quilt-loader"], "0.29.2");
        let done = import(&instances, &archive, Some("copy")).unwrap();
        assert_eq!(done.instance.config, wanted);
        assert!(done.instance.dir.join("config/a.txt").is_file());
    }

    #[cfg(feature = "forge")]
    #[test]
    fn a_forge_pack_is_exported_and_imported() {
        let tmp = TempDir::new("inst_pack_forge");
        let _home = HomeGuard::new(tmp.path());
        let instances = Instances::at(tmp.join("instances"));
        let mut wanted = config("1.20.1");
        wanted.forge = Some("47.4.32".into());
        instances.create("source", &wanted).unwrap();
        let archive = tmp.join("forge.mrpack");
        block_on(instances.export_mrpack("source", &archive, &Default::default())).unwrap();
        let info = rmlib::extra::modrinth::read_mrpack_info(&archive).unwrap();
        assert_eq!(info.dependencies["forge"], "47.4.32");
        let done = import(&instances, &archive, Some("copy")).unwrap();
        assert_eq!(done.instance.config, wanted);

        let server = http::Server::start(|_, stream| http::ok(stream, b"data"));
        for (minecraft, version, expected) in [
            ("1.20.1", "1.20.1-47.4.32", "47.4.32"),
            ("1.7.10", "10.13.4.1614-1.7.10", "10.13.4.1614"),
        ] {
            let deps = format!(r#"{{"minecraft":"{minecraft}","forge":"{version}"}}"#);
            let archive = pack(&tmp, &manifest(&server, &deps), &[]);
            let done = import(&instances, &archive, Some(minecraft)).unwrap();
            assert_eq!(done.instance.config.forge.as_deref(), Some(expected));
        }
        let deps = r#"{"minecraft":"1.20.1","forge":"../x"}"#;
        let archive = pack(&tmp, &manifest(&server, deps), &[]);
        assert!(import(&instances, &archive, Some("bad")).is_err());
    }

    #[cfg(feature = "neoforge")]
    #[test]
    fn neoforge_of_1_20_1_gets_its_full_name() {
        let tmp = TempDir::new("inst_pack_neo");
        let server = http::Server::start(|_, stream| http::ok(stream, b"data"));
        let instances = Instances::at(tmp.join("instances"));
        let deps = r#"{"minecraft":"1.20.1","neoforge":"47.1.106"}"#;
        let archive = pack(&tmp, &manifest(&server, deps), &[]);
        let done = import(&instances, &archive, Some("neo")).unwrap();
        assert_eq!(
            done.instance.config.neoforge.as_deref(),
            Some("1.20.1-47.1.106")
        );
    }

    #[test]
    fn a_failed_import_leaves_nothing() {
        let tmp = TempDir::new("inst_pack_fail");
        let server = http::Server::start(|_, stream| http::status(stream, 404));
        let instances = Instances::at(tmp.join("instances"));
        let archive = pack(&tmp, &manifest(&server, r#"{"minecraft":"1.21"}"#), &[]);
        assert!(import(&instances, &archive, None).is_err());
        assert!(entries(&tmp.join("instances")).is_empty());
    }

    #[test]
    fn preview_mrpack_tells_the_files_and_writes_nothing() {
        let tmp = TempDir::new("inst_preview");
        let instances = Instances::at(tmp.join("instances"));
        let manifest = r#"{"name":"Fun: Pack","versionId":"1.2",
            "dependencies":{"minecraft":"1.21.1"},
            "files":[
              {"path":"mods/a.jar","downloads":["http://127.0.0.1:1/a"],"hashes":{"sha1":"0000000000000000000000000000000000000000"},"fileSize":4},
              {"path":"mods/server.jar","downloads":["http://127.0.0.1:1/s"],"hashes":{"sha1":"0000000000000000000000000000000000000000"},"env":{"client":"unsupported","server":"required"}}]}"#;
        let archive = pack(
            &tmp,
            manifest,
            &[
                ("overrides/config/a.txt", b"common"),
                ("client-overrides/config/a.txt", b"client!"),
                ("overrides/rml.json", b"{}"),
            ],
        );
        let preview = instances.preview_mrpack(&archive).unwrap();
        assert_eq!(preview.name, "Fun- Pack");
        assert_eq!(preview.minecraft, "1.21.1");
        assert_eq!(preview.loader, None);
        let files: Vec<_> = preview
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.size, f.download))
            .collect();
        assert_eq!(
            files,
            [
                ("config/a.txt", Some(7), false),
                ("mods/a.jar", Some(4), true)
            ]
        );
        assert_eq!(
            preview.skipped,
            [
                Skipped::ServerOnly("mods/server.jar".into()),
                Skipped::OwnSettings
            ]
        );
        assert!(!tmp.join("instances").exists());

        let other = pack(
            &tmp,
            r#"{"name":"x","versionId":"1","dependencies":{"minecraft":"1.21.1","liteloader":"1"},"files":[]}"#,
            &[],
        );
        assert!(matches!(
            instances.preview_mrpack(&other),
            Err(InstanceError::UnsupportedLoader(_))
        ));
    }
}

#[test]
fn version_users_names_the_instances_of_a_version() {
    let tmp = TempDir::new("inst_users");
    let instances = Instances::at(tmp.join("instances"));
    instances.create("b", &config("1.0")).unwrap();
    instances.create("a", &config("1.0")).unwrap();
    instances.create("c", &config("2.0")).unwrap();
    assert_eq!(instances.version_users("1.0").unwrap(), ["a", "b"]);
    assert!(instances.version_users("3.0").unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn launch_refuses_a_change_interrupted_after_prepare() {
    let tmp = TempDir::new("inst_pending");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let fun = instances.create("fun", &installed(&tmp)).unwrap();
    let prepared = prepare(&instances, "fun", true).0.unwrap();
    tmp.write(
        "instances/fun/.rml/snapshots/journal.json",
        br#"{"before":1}"#,
    );
    let result = block_on(launch(&prepared, None, |_| {}));
    assert!(matches!(result, Err(InstanceError::Interrupted(name)) if name == fun.name));
    assert!(!prepared.latest_log.exists());
}

#[cfg(unix)]
#[test]
fn launch_refuses_an_instance_renamed_after_prepare() {
    let tmp = TempDir::new("inst_renamed");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    instances.create("fun", &installed(&tmp)).unwrap();
    let prepared = prepare(&instances, "fun", true).0.unwrap();
    instances.rename("fun", "other").unwrap();
    let result = block_on(launch(&prepared, None, |_| {}));
    assert!(matches!(result, Err(InstanceError::NotFound(name)) if name == "fun"));
    assert!(!prepared.latest_log.exists());
}

#[test]
fn an_instance_without_a_name_plays_as_the_default_account() {
    let tmp = TempDir::new("inst_default");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let mut wanted = installed(&tmp);
    wanted.username = None;
    wanted.auth_path = Some(tmp.join("auth"));
    instances.create("fun", &wanted).unwrap();
    let username = || {
        prepare(&instances, "fun", true)
            .0
            .map(|p| p.options.username)
    };
    assert_eq!(username().unwrap(), "MusPlayer");

    tmp.write(
        "auth/accounts.json",
        br#"{"default":{"type":"offline","username":"Steve"}}"#,
    );
    assert_eq!(username().unwrap(), "Steve");
    tmp.write("auth/accounts.json", b"{");
    let error = username().unwrap_err().to_string();
    assert!(error.contains("default account"), "{error}");
}
