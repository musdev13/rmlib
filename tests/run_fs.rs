#![cfg(feature = "core")]

mod common;

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use common::{JavaHomeGuard, TempDir, fake_jdk};
use rmlib::core::run::dto::LaunchContext;
use rmlib::core::run::{
    LaunchEnvironment, LaunchOptions, VersionData, build_arguments, build_argv, build_classpath,
    build_command, build_launch_context, load_forge_version_data, load_quilt_version_data,
    load_version_data, prepare_paths, run_client, verify_libraries,
};
use serde_json::{Value, json};

fn env() -> LaunchEnvironment {
    LaunchEnvironment {
        my_os: "linux".to_string(),
        my_arch: "64".to_string(),
    }
}

fn context() -> LaunchContext {
    LaunchContext {
        my_os: "linux".to_string(),
        my_arch: "64".to_string(),
        placeholders: HashMap::new(),
    }
}

fn minimal_version_json() -> Value {
    json!({
        "id": "1.20.1",
        "type": "release",
        "mainClass": "net.minecraft.client.main.Main",
        "assetIndex": { "id": "5" },
        "libraries": [],
        "arguments": {
            "jvm": ["-Djava.library.path=${natives_directory}"],
            "game": ["--username", "${auth_player_name}"]
        }
    })
}

#[test]
fn prepare_paths_success() {
    let dir = TempDir::new("prepare_ok");
    let versions = dir.join("versions");
    let libs = dir.join("libs");
    let assets = dir.join("assets");
    let native = dir.join("natives");
    let game = dir.join("game");

    let version_dir = versions.join("1.20.1");
    fs::create_dir_all(&version_dir).unwrap();
    fs::write(version_dir.join("1.20.1.json"), b"{}").unwrap();

    let paths = prepare_paths(
        "1.20.1",
        versions.to_str().unwrap(),
        assets.to_str().unwrap(),
        libs.to_str().unwrap(),
        native.to_str().unwrap(),
        game.to_str().unwrap(),
    )
    .unwrap();

    assert_eq!(paths.versions, musutils_expand(&versions));
    assert_eq!(
        paths.version_json,
        musutils_expand(&versions)
            .join("1.20.1")
            .join("1.20.1.json")
    );
    assert_eq!(
        paths.client_jar,
        musutils_expand(&versions).join("1.20.1").join("1.20.1.jar")
    );
}

#[test]
fn prepare_paths_missing_json_err() {
    let dir = TempDir::new("prepare_missing");
    let versions = dir.join("versions");
    fs::create_dir_all(&versions).unwrap();

    let err = prepare_paths(
        "1.20.1",
        versions.to_str().unwrap(),
        dir.join("assets").to_str().unwrap(),
        dir.join("libs").to_str().unwrap(),
        dir.join("native").to_str().unwrap(),
        dir.join("game").to_str().unwrap(),
    )
    .err()
    .unwrap();
    assert!(err.contains("client json not found"));
}

fn musutils_expand(p: &std::path::Path) -> PathBuf {
    let s = p.to_str().unwrap().to_string();
    let mut parts = Vec::new();
    for c in s.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    if s.starts_with('/') {
        PathBuf::from(format!("/{}", joined))
    } else {
        PathBuf::from(joined)
    }
}

#[test]
fn load_version_data_without_modloader() {
    let dir = TempDir::new("lvd_plain");
    let versions = dir.join("versions");
    let libs = dir.join("libs");
    let assets = dir.join("assets");
    let native = dir.join("natives");
    let game = dir.join("game");
    let version_dir = versions.join("1.20.1");
    fs::create_dir_all(&version_dir).unwrap();
    fs::write(
        version_dir.join("1.20.1.json"),
        minimal_version_json().to_string(),
    )
    .unwrap();

    let paths = prepare_paths(
        "1.20.1",
        versions.to_str().unwrap(),
        assets.to_str().unwrap(),
        libs.to_str().unwrap(),
        native.to_str().unwrap(),
        game.to_str().unwrap(),
    )
    .unwrap();

    let data = load_version_data("1.20.1", None, None, &paths, false).unwrap();
    assert_eq!(data.main_class, "net.minecraft.client.main.Main");
    assert_eq!(data.asset_index_name, "5");
    assert!(data.modloader_json.is_none());
    assert_eq!(data.loader_libs_path, musutils_expand(&libs));
}

#[test]
fn load_version_data_asset_index_legacy_fallback() {
    let dir = TempDir::new("lvd_legacy");
    let paths = make_paths_with_json(
        &dir,
        json!({
            "id": "1.20.1",
            "mainClass": "Main"
        }),
    );

    let data = load_version_data("1.20.1", None, None, &paths, false).unwrap();
    assert_eq!(data.asset_index_name, "legacy");
}

#[test]
fn load_version_data_missing_main_class_err() {
    let dir = TempDir::new("lvd_nomain");
    let paths = make_paths_with_json(&dir, json!({"id": "1.20.1"}));

    let err = load_version_data("1.20.1", None, None, &paths, false)
        .err()
        .unwrap();
    assert!(err.contains("mainClass"));
}

#[test]
fn load_version_data_fabric_profile_present() {
    let dir = TempDir::new("lvd_fabric");
    let paths = make_paths_with_json(&dir, minimal_version_json());

    let fabric_json = json!({"mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient"});
    let fabric_dir = paths
        .versions
        .join("modloaders")
        .join("fabric")
        .join("1.20.1");
    fs::create_dir_all(&fabric_dir).unwrap();
    fs::write(
        fabric_dir.join("0.15.0.json"),
        serde_json::to_vec(&fabric_json).unwrap(),
    )
    .unwrap();

    let data = load_version_data("1.20.1", Some("0.15.0"), None, &paths, false).unwrap();
    assert_eq!(
        data.main_class,
        "net.fabricmc.loader.impl.launch.knot.KnotClient"
    );
    assert!(data.modloader_json.is_some());
    assert_eq!(
        data.loader_libs_path,
        paths.libs.join("modloaders").join("fabric")
    );
}

#[test]
fn quilt_profile_goes_before_the_game_on_the_classpath() {
    let dir = TempDir::new("lvd_quilt");
    let mut version = minimal_version_json();
    version["libraries"] = json!([{"name": "org.ow2.asm:asm:9.3"}, {"name": "g:game:1"}]);
    let paths = make_paths_with_json(&dir, version);
    let missing = load_quilt_version_data("1.20.1", "0.26.4", &paths, false)
        .err()
        .unwrap();
    assert!(
        missing.contains("Quilt 0.26.4 is not installed"),
        "got: {missing}"
    );

    let profile = json!({
        "id": "quilt-loader-0.26.4-1.20.1", "inheritsFrom": "1.20.1",
        "mainClass": "org.quiltmc.loader.impl.launch.knot.KnotClient",
        "arguments": {"game": [], "jvm": ["-XX:+UnlockDiagnosticVMOptions"]},
        "libraries": [
            {"name": "org.ow2.asm:asm:9.6", "url": "https://maven.fabricmc.net/"},
            {"name": "org.quiltmc:quilt-loader:0.26.4", "url": "https://maven.quiltmc.org/"},
        ],
    });
    let quilt_dir = paths.versions.join("modloaders/quilt/1.20.1");
    fs::create_dir_all(&quilt_dir).unwrap();
    fs::write(quilt_dir.join("0.26.4.json"), profile.to_string()).unwrap();
    let loader_libs = paths.libs.join("modloaders/quilt");
    for jar in [
        loader_libs.join("org/ow2/asm/asm/9.6/asm-9.6.jar"),
        loader_libs.join("org/quiltmc/quilt-loader/0.26.4/quilt-loader-0.26.4.jar"),
        paths.libs.join("org/ow2/asm/asm/9.3/asm-9.3.jar"),
        paths.libs.join("g/game/1/game-1.jar"),
    ] {
        fs::create_dir_all(jar.parent().unwrap()).unwrap();
        fs::write(jar, b"").unwrap();
    }

    // What `build_command` starts, with every part of the profile
    let argv = build_argv(
        &LaunchOptions {
            version_id: "1.20.1".into(),
            quilt_version: Some("0.26.4".into()),
            username: "Steve".into(),
            versions_path: paths.versions.to_string_lossy().into_owned(),
            assets_path: dir.join("assets").to_string_lossy().into_owned(),
            libs_path: paths.libs.to_string_lossy().into_owned(),
            native_path: dir.join("natives").to_string_lossy().into_owned(),
            game_path: dir.join("game").to_string_lossy().into_owned(),
            java_path: Some("java".into()),
            ..Default::default()
        },
        true,
    );
    let argv = argv.unwrap();
    assert!(argv.iter().any(|a| a == "-XX:+UnlockDiagnosticVMOptions"));

    let data = load_quilt_version_data("1.20.1", "0.26.4", &paths, false).unwrap();
    assert_eq!(
        data.main_class,
        "org.quiltmc.loader.impl.launch.knot.KnotClient"
    );
    assert!(argv.contains(&data.main_class));
    assert_eq!(data.loader_libs_path, loader_libs);
    let classpath = build_classpath(
        &data.version_json,
        data.modloader_json.as_ref(),
        &paths,
        &data.loader_libs_path,
        &env(),
    )
    .unwrap()
    .classpath;
    let names: Vec<&str> = classpath
        .split(if cfg!(windows) { ';' } else { ':' })
        .filter_map(|p| p.rsplit(['/', '\\']).next())
        .collect();
    // The library of the loader replaces that of the game
    assert_eq!(
        names,
        ["asm-9.6.jar", "quilt-loader-0.26.4.jar", "game-1.jar"]
    );
}

#[test]
fn old_forge_replaces_the_arguments_of_the_game() {
    let dir = TempDir::new("lvd_forge");
    let mut version = minimal_version_json();
    version["minecraftArguments"] = json!("--username ${auth_player_name} --version vanilla");
    version["libraries"] = json!([{"name": "org.apache.logging.log4j:log4j-core:2.8.1"}]);
    let paths = make_paths_with_json(&dir, version);
    let missing = load_forge_version_data("1.20.1", "14.23.5.2864", &paths, false)
        .err()
        .unwrap();
    assert!(
        missing.contains("Forge 14.23.5.2864 is not installed"),
        "got: {missing}"
    );
    let opts = LaunchOptions {
        version_id: "1.20.1".into(),
        forge_version: Some("14.23.5.2864".into()),
        username: "Steve".into(),
        versions_path: paths.versions.to_string_lossy().into_owned(),
        assets_path: dir.join("assets").to_string_lossy().into_owned(),
        libs_path: paths.libs.to_string_lossy().into_owned(),
        native_path: dir.join("natives").to_string_lossy().into_owned(),
        game_path: dir.join("game").to_string_lossy().into_owned(),
        java_path: Some("java".into()),
        ..Default::default()
    };
    let with_log4j = |version: &str| {
        let profile = json!({
            "inheritsFrom": "1.20.1", "mainClass": "net.minecraft.launchwrapper.Launch",
            "minecraftArguments": "--username ${auth_player_name} --tweakClass a.B",
            "libraries": [{"name": format!("org.apache.logging.log4j:log4j-core:{version}")}],
        });
        let file = "modloaders/forge/1.20.1/14.23.5.2864.json";
        let file = paths.versions.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, profile.to_string()).unwrap();
    };
    let jar = |libs: &std::path::Path, version: &str| {
        let dir = libs.join(format!("org/apache/logging/log4j/log4j-core/{version}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(format!("log4j-core-{version}.jar")), b"").unwrap();
    };
    jar(&paths.libs, "2.8.1");

    let forge_libs = paths.libs.join("modloaders/forge");
    jar(&forge_libs, "2.15.0");
    with_log4j("2.15.0");
    let argv = build_argv(&opts, true).unwrap();
    let end = argv
        .iter()
        .position(|a| a == "net.minecraft.launchwrapper.Launch");
    assert_eq!(
        argv[end.unwrap() + 1..],
        ["--username", "Steve", "--tweakClass", "a.B"]
    );
    assert!(!argv.iter().any(|a| a.contains("log4j2")), "{argv:?}");

    jar(&forge_libs, "2.11.2");
    with_log4j("2.11.2");
    let argv = build_argv(&opts, true).unwrap();
    assert!(argv.contains(&"-Dlog4j2.formatMsgNoLookups=true".to_string()));
    // Not on disk, so that of the game counts
    with_log4j("2.17.0");
    let error = build_argv(&opts, true).unwrap_err();
    assert!(error.contains("log4j2_112-116.xml"), "{error}");
}

#[test]
fn load_version_data_loader_profile_missing_err() {
    let dir = TempDir::new("lvd_loader_missing");
    let paths = make_paths_with_json(&dir, minimal_version_json());

    let fabric = load_version_data("1.20.1", Some("0.99.0"), None, &paths, false)
        .err()
        .unwrap();
    assert!(
        fabric.contains("Fabric 0.99.0 is not installed"),
        "got: {fabric}"
    );
    assert!(fabric.contains("0.99.0.json"), "got: {fabric}");

    let neoforge = load_version_data("1.20.1", None, Some("47.1.99"), &paths, false)
        .err()
        .unwrap();
    assert!(
        neoforge.contains("NeoForge 47.1.99 is not installed"),
        "got: {neoforge}"
    );
    assert!(neoforge.contains("47.1.99.json"), "got: {neoforge}");
}

#[test]
fn load_version_data_neoforge_profile_present() {
    let dir = TempDir::new("lvd_neo");
    let paths = make_paths_with_json(&dir, minimal_version_json());

    let neoforge_json = json!({"mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher"});
    let neo_dir = paths
        .versions
        .join("modloaders")
        .join("neoforge")
        .join("1.20.1")
        .join("20.4.100");
    fs::create_dir_all(&neo_dir).unwrap();
    fs::write(
        neo_dir.join("20.4.100.json"),
        serde_json::to_vec(&neoforge_json).unwrap(),
    )
    .unwrap();

    let data = load_version_data("1.20.1", None, Some("20.4.100"), &paths, false).unwrap();
    assert_eq!(
        data.main_class,
        "cpw.mods.bootstraplauncher.BootstrapLauncher"
    );
    assert_eq!(
        data.loader_libs_path,
        paths.libs.join("modloaders").join("neoforge")
    );
}

#[test]
fn load_version_data_missing_version_json_err() {
    let dir = TempDir::new("lvd_missing");
    let paths = make_paths_with_json(&dir, minimal_version_json());
    fs::remove_file(&paths.version_json).unwrap();

    let err = load_version_data("1.20.1", None, None, &paths, false)
        .err()
        .unwrap();
    assert!(err.contains("failed to read client json"));
}

fn make_paths_with_json(dir: &TempDir, json_value: Value) -> rmlib::core::run::LaunchPaths {
    let versions = dir.join("versions");
    let libs = dir.join("libs");
    let assets = dir.join("assets");
    let native = dir.join("natives");
    let game = dir.join("game");
    let version_dir = versions.join("1.20.1");
    fs::create_dir_all(&version_dir).unwrap();
    fs::write(
        version_dir.join("1.20.1.json"),
        serde_json::to_vec(&json_value).unwrap(),
    )
    .unwrap();
    prepare_paths(
        "1.20.1",
        versions.to_str().unwrap(),
        assets.to_str().unwrap(),
        libs.to_str().unwrap(),
        native.to_str().unwrap(),
        game.to_str().unwrap(),
    )
    .unwrap()
}

#[test]
fn verify_libraries_only_existing_files_are_returned() {
    let dir = TempDir::new("vl_exist");
    let libs = dir.join("libs");
    fs::create_dir_all(&libs).unwrap();
    let jar_rel = "com/example/lib/1.0/lib-1.0.jar";
    let jar_path = libs.join(jar_rel);
    fs::create_dir_all(jar_path.parent().unwrap()).unwrap();
    fs::write(&jar_path, b"jar").unwrap();

    let version_json = json!({
        "libraries": [
            {"name": "com.example:lib:1.0", "downloads": {"artifact": {"path": jar_rel}}},
            {"name": "com.example:missing:1.0", "downloads": {"artifact": {"path": "com/example/missing/1.0/missing-1.0.jar"}}}
        ]
    });

    let out = verify_libraries(&version_json, &libs, &context()).unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].key, "com.example:lib");
    assert_eq!(out[0].path, jar_path);
}

#[test]
fn verify_libraries_skips_by_rules() {
    let dir = TempDir::new("vl_rules");
    let libs = dir.join("libs");
    let jar = libs.join("a.jar");
    fs::create_dir_all(&libs).unwrap();
    fs::write(&jar, b"jar").unwrap();

    let version_json = json!({
        "libraries": [
            {
                "name": "x:y:1",
                "rules": [{"action": "allow", "os": {"name": "windows"}}],
                "downloads": {"artifact": {"path": "a.jar"}}
            }
        ]
    });

    let out = verify_libraries(&version_json, &libs, &context()).unwrap();
    assert!(out.is_empty());
}

#[test]
fn verify_libraries_no_libraries_field() {
    let dir = TempDir::new("vl_empty");
    let libs = dir.join("libs");
    fs::create_dir_all(&libs).unwrap();
    let out = verify_libraries(&json!({}), &libs, &context()).unwrap();
    assert!(out.is_empty());
}

#[test]
fn build_classpath_deduplicates_and_adds_client_jar() {
    let dir = TempDir::new("cp_dedup");
    let libs = dir.join("libs");
    let versions = dir.join("versions");
    fs::create_dir_all(&libs).unwrap();
    let jar_rel = "com/x/lib/1.0/lib-1.0.jar";
    let jar = libs.join(jar_rel);
    fs::create_dir_all(jar.parent().unwrap()).unwrap();
    fs::write(&jar, b"jar").unwrap();

    let client_jar = versions.join("1.20.1").join("1.20.1.jar");
    fs::create_dir_all(client_jar.parent().unwrap()).unwrap();
    fs::write(&client_jar, b"client").unwrap();

    let paths = rmlib::core::run::LaunchPaths {
        versions: versions.clone(),
        assets: dir.join("assets"),
        libs: libs.clone(),
        native: dir.join("natives"),
        game: dir.join("game"),
        version_json: versions.join("1.20.1").join("1.20.1.json"),
        client_jar,
    };

    let version_json = json!({
        "libraries": [
            {"name": "com.x:lib:1.0", "downloads": {"artifact": {"path": jar_rel}}},
            {"name": "com.x:lib:1.0", "downloads": {"artifact": {"path": jar_rel}}}
        ]
    });

    let cp = build_classpath(&version_json, None, &paths, &libs, &env()).unwrap();
    let sep = if cfg!(windows) { ";" } else { ":" };
    assert_eq!(cp.separator, sep);

    let entries: Vec<&str> = cp.classpath.split(sep).collect();
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().any(|e| e.ends_with("lib-1.0.jar")));
    assert!(entries.iter().any(|e| e.ends_with("1.20.1.jar")));
}

#[test]
fn build_launch_context_placeholders() {
    let dir = TempDir::new("ctx_placeholders");
    let paths = rmlib::core::run::LaunchPaths {
        versions: dir.join("versions"),
        assets: dir.join("assets"),
        libs: dir.join("libs"),
        native: dir.join("natives"),
        game: dir.join("game"),
        version_json: PathBuf::new(),
        client_jar: PathBuf::new(),
    };

    let data = VersionData {
        version_json: json!({"type": "release"}),
        modloader_json: None,
        main_class: "Main".to_string(),
        asset_index_name: "5".to_string(),
        loader_libs_path: paths.libs.clone(),
    };

    let cp = rmlib::core::run::ClasspathData {
        classpath: "a:b".to_string(),
        separator: ":".to_string(),
    };

    let context = build_launch_context(
        "1.20.1",
        "Steve",
        "uuid-123",
        "xuid-1",
        "token-abc",
        false,
        &data,
        &paths,
        &env(),
        &cp,
    );

    assert_eq!(context.my_os, "linux");
    assert_eq!(context.my_arch, "64");
    assert_eq!(
        context.placeholders.get("auth_player_name").unwrap(),
        "Steve"
    );
    assert_eq!(context.placeholders.get("auth_uuid").unwrap(), "uuid-123");
    assert_eq!(
        context.placeholders.get("auth_access_token").unwrap(),
        "token-abc"
    );
    assert_eq!(context.placeholders.get("auth_xuid").unwrap(), "xuid-1");
    assert_eq!(context.placeholders.get("user_type").unwrap(), "msa");
    assert_eq!(context.placeholders.get("version_name").unwrap(), "1.20.1");
    assert_eq!(context.placeholders.get("version_type").unwrap(), "release");
    assert_eq!(context.placeholders.get("assets_index_name").unwrap(), "5");
    assert_eq!(context.placeholders.get("classpath").unwrap(), "a:b");
    assert_eq!(
        context.placeholders.get("classpath_separator").unwrap(),
        ":"
    );
    assert_eq!(
        context.placeholders.get("launcher_name").unwrap(),
        rmlib::NAME
    );
    assert_eq!(
        context.placeholders.get("launcher_version").unwrap(),
        rmlib::VERSION
    );
    assert_eq!(
        context.placeholders.get("clientid").unwrap(),
        rmlib::CLIENT_ID
    );
}

#[test]
fn build_launch_context_user_type_ely_is_mojang() {
    let dir = TempDir::new("ctx_ely");
    let paths = rmlib::core::run::LaunchPaths {
        versions: dir.join("versions"),
        assets: dir.join("assets"),
        libs: dir.join("libs"),
        native: dir.join("natives"),
        game: dir.join("game"),
        version_json: PathBuf::new(),
        client_jar: PathBuf::new(),
    };
    let data = VersionData {
        version_json: json!({"type": "release"}),
        modloader_json: None,
        main_class: "Main".to_string(),
        asset_index_name: "5".to_string(),
        loader_libs_path: paths.libs.clone(),
    };
    let cp = rmlib::core::run::ClasspathData {
        classpath: "x".to_string(),
        separator: ":".to_string(),
    };
    let context = build_launch_context(
        "1.20.1",
        "Steve",
        "u",
        "x",
        "t",
        true,
        &data,
        &paths,
        &env(),
        &cp,
    );
    assert_eq!(context.placeholders.get("user_type").unwrap(), "mojang");
}

#[test]
fn build_arguments_includes_ram_and_library_path() {
    let dir = TempDir::new("args_basic");
    let paths = rmlib::core::run::LaunchPaths {
        versions: dir.join("versions"),
        assets: dir.join("assets"),
        libs: dir.join("libs"),
        native: dir.join("natives"),
        game: dir.join("game"),
        version_json: PathBuf::new(),
        client_jar: PathBuf::new(),
    };
    let data = VersionData {
        version_json: json!({"arguments": {"jvm": ["-Dfoo=bar"], "game": ["--x"]}}),
        modloader_json: None,
        main_class: "Main".to_string(),
        asset_index_name: "5".to_string(),
        loader_libs_path: paths.libs.clone(),
    };
    let cp = rmlib::core::run::ClasspathData {
        classpath: "cp.jar".to_string(),
        separator: ":".to_string(),
    };
    let context = build_launch_context(
        "1.20.1",
        "Steve",
        "u",
        "x",
        "t",
        false,
        &data,
        &paths,
        &env(),
        &cp,
    );

    let args = build_arguments(
        "2G",
        false,
        false,
        None,
        &paths,
        &data,
        &context,
        &cp,
        &[],
        &[],
        false,
    );

    assert!(args.jvm_args.contains(&"-Xmx2G".to_string()));
    assert!(
        args.jvm_args
            .iter()
            .any(|a| a.starts_with("-Djava.library.path="))
    );
    assert!(args.jvm_args.contains(&"-Dfoo=bar".to_string()));
    assert!(args.jvm_args.contains(&"-cp".to_string()));
    assert!(args.jvm_args.contains(&"cp.jar".to_string()));
    assert!(args.game_args.contains(&"--x".to_string()));
}

#[test]
fn build_arguments_custom_jvm_and_game_args_appended() {
    let dir = TempDir::new("args_custom");
    let paths = rmlib::core::run::LaunchPaths {
        versions: dir.join("versions"),
        assets: dir.join("assets"),
        libs: dir.join("libs"),
        native: dir.join("natives"),
        game: dir.join("game"),
        version_json: PathBuf::new(),
        client_jar: PathBuf::new(),
    };
    let data = VersionData {
        version_json: json!({"arguments": {"jvm": [], "game": []}}),
        modloader_json: None,
        main_class: "Main".to_string(),
        asset_index_name: "5".to_string(),
        loader_libs_path: paths.libs.clone(),
    };
    let cp = rmlib::core::run::ClasspathData {
        classpath: "cp.jar".to_string(),
        separator: ":".to_string(),
    };
    let context = build_launch_context(
        "1.20.1",
        "S",
        "u",
        "x",
        "t",
        false,
        &data,
        &paths,
        &env(),
        &cp,
    );

    let args = build_arguments(
        "1G",
        false,
        false,
        None,
        &paths,
        &data,
        &context,
        &cp,
        &["-Dcustom=1".to_string()],
        &["--custom".to_string()],
        false,
    );
    assert!(args.jvm_args.contains(&"-Dcustom=1".to_string()));
    assert!(args.game_args.contains(&"--custom".to_string()));
}

#[test]
fn build_arguments_minecraft_arguments_field_used_for_old_versions() {
    let dir = TempDir::new("args_legacy");
    let paths = rmlib::core::run::LaunchPaths {
        versions: dir.join("versions"),
        assets: dir.join("assets"),
        libs: dir.join("libs"),
        native: dir.join("natives"),
        game: dir.join("game"),
        version_json: PathBuf::new(),
        client_jar: PathBuf::new(),
    };
    let data = VersionData {
        version_json: json!({"minecraftArguments": "--username ${auth_player_name} --gameDir ${game_directory}"}),
        modloader_json: None,
        main_class: "Main".to_string(),
        asset_index_name: "5".to_string(),
        loader_libs_path: paths.libs.clone(),
    };
    let cp = rmlib::core::run::ClasspathData {
        classpath: "cp.jar".to_string(),
        separator: ":".to_string(),
    };
    let context = build_launch_context(
        "1.20.1",
        "Steve",
        "u",
        "x",
        "t",
        false,
        &data,
        &paths,
        &env(),
        &cp,
    );

    let args = build_arguments(
        "2G",
        false,
        false,
        None,
        &paths,
        &data,
        &context,
        &cp,
        &[],
        &[],
        false,
    );
    assert!(args.game_args.contains(&"--username".to_string()));
    assert!(args.game_args.contains(&"${auth_player_name}".to_string()));
    assert!(args.game_args.contains(&"--gameDir".to_string()));
}

#[test]
fn build_arguments_ely_adds_javaagent_when_jar_exists() {
    let dir = TempDir::new("args_ely");
    let libs = dir.join("libs");
    let injector = libs.join("authlib-injector.jar");
    fs::create_dir_all(&libs).unwrap();
    fs::write(&injector, b"jar").unwrap();

    let paths = rmlib::core::run::LaunchPaths {
        versions: dir.join("versions"),
        assets: dir.join("assets"),
        libs: libs.clone(),
        native: dir.join("natives"),
        game: dir.join("game"),
        version_json: PathBuf::new(),
        client_jar: PathBuf::new(),
    };
    let data = VersionData {
        version_json: json!({}),
        modloader_json: None,
        main_class: "Main".to_string(),
        asset_index_name: "5".to_string(),
        loader_libs_path: libs.clone(),
    };
    let cp = rmlib::core::run::ClasspathData {
        classpath: "cp.jar".to_string(),
        separator: ":".to_string(),
    };
    let context = build_launch_context(
        "1.20.1",
        "S",
        "u",
        "x",
        "t",
        true,
        &data,
        &paths,
        &env(),
        &cp,
    );

    let args = build_arguments(
        "2G",
        true,
        false,
        None,
        &paths,
        &data,
        &context,
        &cp,
        &[],
        &[],
        false,
    );
    assert!(
        args.jvm_args
            .iter()
            .any(|a| a.starts_with("-javaagent:") && a.contains("authlib-injector.jar"))
    );
}

#[test]
fn build_arguments_ely_betafix_uses_proxy_port() {
    let dir = TempDir::new("args_betafix");
    let paths = rmlib::core::run::LaunchPaths {
        versions: dir.join("versions"),
        assets: dir.join("assets"),
        libs: dir.join("libs"),
        native: dir.join("natives"),
        game: dir.join("game"),
        version_json: PathBuf::new(),
        client_jar: PathBuf::new(),
    };
    let data = VersionData {
        version_json: json!({}),
        modloader_json: None,
        main_class: "Main".to_string(),
        asset_index_name: "5".to_string(),
        loader_libs_path: paths.libs.clone(),
    };
    let cp = rmlib::core::run::ClasspathData {
        classpath: "cp.jar".to_string(),
        separator: ":".to_string(),
    };
    let context = build_launch_context(
        "1.20.1",
        "S",
        "u",
        "x",
        "t",
        true,
        &data,
        &paths,
        &env(),
        &cp,
    );

    let args = build_arguments(
        "2G",
        true,
        true,
        None,
        &paths,
        &data,
        &context,
        &cp,
        &[],
        &[],
        false,
    );
    assert!(
        args.jvm_args
            .iter()
            .any(|a| a == "-Dhttp.proxyHost=127.0.0.1")
    );
    assert!(args.jvm_args.iter().any(|a| a == "-Dhttp.proxyPort=43523"));
}

#[test]
fn build_arguments_betafix_without_ely() {
    let dir = TempDir::new("args_bf_only");
    let paths = rmlib::core::run::LaunchPaths {
        versions: dir.join("versions"),
        assets: dir.join("assets"),
        libs: dir.join("libs"),
        native: dir.join("natives"),
        game: dir.join("game"),
        version_json: PathBuf::new(),
        client_jar: PathBuf::new(),
    };
    let data = VersionData {
        version_json: json!({}),
        modloader_json: None,
        main_class: "Main".to_string(),
        asset_index_name: "5".to_string(),
        loader_libs_path: paths.libs.clone(),
    };
    let cp = rmlib::core::run::ClasspathData {
        classpath: "cp.jar".to_string(),
        separator: ":".to_string(),
    };
    let context = build_launch_context(
        "1.20.1",
        "S",
        "u",
        "x",
        "t",
        false,
        &data,
        &paths,
        &env(),
        &cp,
    );

    let args = build_arguments(
        "2G",
        false,
        true,
        None,
        &paths,
        &data,
        &context,
        &cp,
        &[],
        &[],
        false,
    );
    assert!(
        args.jvm_args
            .iter()
            .any(|a| a == "-Dhttp.proxyHost=betacraft.uk")
    );
}

fn options_for(paths: &rmlib::core::run::LaunchPaths) -> LaunchOptions {
    LaunchOptions {
        version_id: "1.20.1".into(),
        ram_count: "1G".into(),
        username: "Steve".into(),
        profile_name: None,
        uuid: "uuid-1".into(),
        xuid: "xuid-1".into(),
        token: "token".into(),
        versions_path: paths.versions.to_str().unwrap().into(),
        assets_path: paths.assets.to_str().unwrap().into(),
        libs_path: paths.libs.to_str().unwrap().into(),
        native_path: paths.native.to_str().unwrap().into(),
        game_path: paths.game.to_str().unwrap().into(),
        ..Default::default()
    }
}

#[test]
fn build_argv_fills_arguments_of_old_versions() {
    let dir = TempDir::new("argv_old");
    let mut version = minimal_version_json();
    version.as_object_mut().unwrap().remove("arguments");
    version["minecraftArguments"] =
        json!("${auth_player_name} ${auth_session} --userProperties ${user_properties}");
    let paths = make_paths_with_json(&dir, version);
    let mut opts = options_for(&paths);
    opts.uuid = "00000000-0000-0000-0000-000000000001".into();

    let argv = build_argv(&opts, false).unwrap();

    assert_eq!(
        argv[argv.len() - 4..],
        [
            "Steve",
            "token:token:00000000000000000000000000000001",
            "--userProperties",
            "{}"
        ]
    );
}

#[test]
fn build_argv_points_old_versions_to_assets_with_names() {
    for (index, expected) in [
        ("legacy", "assets/virtual/legacy"),
        ("pre-1.6", "assets"),
        ("1.7.4", "assets"),
    ] {
        let dir = TempDir::new("argv_assets");
        let mut version = minimal_version_json();
        version.as_object_mut().unwrap().remove("arguments");
        version["assets"] = json!(index);
        version["minecraftArguments"] = json!("--assetsDir ${game_assets}");
        let paths = make_paths_with_json(&dir, version);

        let argv = build_argv(&options_for(&paths), false).unwrap();

        assert_eq!(
            std::path::Path::new(argv.last().unwrap()),
            dir.join(expected),
            "{index}"
        );
    }
}

#[test]
fn build_argv_end_to_end() {
    let dir = TempDir::new("build_argv");
    let paths = make_paths_with_json(&dir, minimal_version_json());

    let argv = build_argv(&options_for(&paths), false).unwrap();

    assert_eq!(argv[0], "java");
    assert!(argv.contains(&"net.minecraft.client.main.Main".to_string()));
    assert!(argv.contains(&"-Xmx1G".to_string()));
    assert!(argv.contains(&"Steve".to_string()));
    assert!(argv.contains(&"--username".to_string()));
}

#[test]
fn build_command_returns_string() {
    let dir = TempDir::new("build_command");
    let paths = make_paths_with_json(&dir, minimal_version_json());

    let cmd = build_command(&options_for(&paths), false).unwrap();

    assert!(cmd.starts_with("java "));
    assert!(cmd.contains("net.minecraft.client.main.Main"));
    assert!(cmd.contains("-Xmx1G"));
}

#[test]
fn build_argv_missing_version_json_err() {
    let dir = TempDir::new("build_argv_missing");
    let paths = make_paths_with_json(&dir, minimal_version_json());
    fs::remove_file(&paths.version_json).unwrap();

    let err = build_argv(&options_for(&paths), false).unwrap_err();
    assert!(err.contains("client json not found"));
}

#[test]
fn verify_libraries_keeps_non_native_with_digits_in_name() {
    let dir = TempDir::new("vl_digits");
    let libs = dir.join("libs");
    fs::create_dir_all(&libs).unwrap();

    let cases = [
        (
            "guava-32.1.2-jre",
            "com/google/guava/guava/32.1.2-jre/guava-32.1.2-jre.jar",
            "com.google.guava:guava:32.1.2-jre",
        ),
        (
            "JarJarMetadata-0.4.1",
            "net/neoforged/JarJarMetadata/0.4.1/JarJarMetadata-0.4.1.jar",
            "net.neoforged:JarJarMetadata:0.4.1",
        ),
    ];

    for (_, rel, _) in &cases {
        let path = libs.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"jar").unwrap();
    }

    let libraries: Vec<serde_json::Value> = cases
        .iter()
        .map(|(_, rel, name)| {
            json!({
                "name": name,
                "downloads": {"artifact": {"path": rel}}
            })
        })
        .collect();

    let version_json = json!({ "libraries": libraries });
    let out = verify_libraries(&version_json, &libs, &context()).unwrap();
    assert_eq!(out.len(), 2, "both non-native libs must be kept");
}

#[test]
fn verify_libraries_still_filters_native_by_arch() {
    let dir = TempDir::new("vl_native_arch");
    let libs = dir.join("libs");
    fs::create_dir_all(&libs).unwrap();

    let rel = "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows-arm64.jar";
    let path = libs.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"jar").unwrap();

    let version_json = json!({
        "libraries": [
            {
                "name": "org.lwjgl:lwjgl:3.3.3:natives-windows-arm64",
                "natives": {"windows": "natives-windows-${arch}"},
                "downloads": {"artifact": {"path": rel}}
            }
        ]
    });

    // context() is x86_64 ("64"), so arm64 native must be dropped.
    let out = verify_libraries(&version_json, &libs, &context()).unwrap();
    assert!(out.is_empty(), "arm64 native must be filtered on x86_64");
}

#[test]
fn launch_options_default_values() {
    let opts = LaunchOptions {
        game_path: "game".into(),
        ..Default::default()
    };
    assert_eq!(opts.ram_count, "2G");
    assert!(opts.java_path.is_none());
    assert!(opts.runtime_path.is_none());
    assert_eq!(opts.spawn_dir(), "game");

    let opts = LaunchOptions {
        spawn_path: Some("spawn".into()),
        ..opts
    };
    assert_eq!(opts.spawn_dir(), "spawn");
}

#[test]
fn build_argv_puts_account_fields_in_their_arguments() {
    let dir = TempDir::new("argv_account");
    let mut version_json = minimal_version_json();
    version_json["arguments"]["game"] = json!([
        "--uuid",
        "${auth_uuid}",
        "--xuid",
        "${auth_xuid}",
        "--accessToken",
        "${auth_access_token}"
    ]);
    let paths = make_paths_with_json(&dir, version_json);

    let argv = build_argv(&options_for(&paths), false).unwrap();
    let value_of = |flag: &str| {
        let i = argv.iter().position(|a| a == flag).unwrap();
        argv[i + 1].as_str()
    };
    assert_eq!(value_of("--uuid"), "uuid-1");
    assert_eq!(value_of("--xuid"), "xuid-1");
    assert_eq!(value_of("--accessToken"), "token");
}

fn install_fake_java(dir: &TempDir) -> PathBuf {
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    // The minimal version has no javaVersion, so it needs jre-legacy
    let java = dir.write(&format!("runtime/jre-legacy/bin/{exe}"), b"");
    dir.write("runtime/jre-legacy/.version", b"8");
    java
}

#[test]
fn build_argv_uses_installed_java() {
    let dir = TempDir::new("argv_installed_java");
    let paths = make_paths_with_json(&dir, minimal_version_json());
    let java = install_fake_java(&dir);
    let opts = LaunchOptions {
        runtime_path: Some(dir.join("runtime").to_str().unwrap().into()),
        ..options_for(&paths)
    };

    assert_eq!(PathBuf::from(&build_argv(&opts, false).unwrap()[0]), java);

    // Without runtime_path the installed Java is not looked for
    assert_eq!(build_argv(&options_for(&paths), false).unwrap()[0], "java");
}

#[test]
fn build_argv_uses_system_java_without_installed_one() {
    let dir = TempDir::new("argv_system_java");
    let mut version = minimal_version_json();
    version["javaVersion"] = json!({ "component": "java-runtime-test", "majorVersion": 99 });
    let paths = make_paths_with_json(&dir, version);
    let system = fake_jdk(&dir.join("jdk"), musutils::os::get_arch().as_str());
    let _env = JavaHomeGuard::new(&dir.join("jdk"), &dir.join("home"));
    let opts = LaunchOptions {
        runtime_path: Some(dir.join("runtime").to_str().unwrap().into()),
        ..options_for(&paths)
    };

    assert_eq!(PathBuf::from(&build_argv(&opts, false).unwrap()[0]), system);

    // The installed build comes first
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    let installed = dir.write(&format!("runtime/java-runtime-test/bin/{exe}"), b"");
    dir.write("runtime/java-runtime-test/.version", b"99");
    assert_eq!(
        PathBuf::from(&build_argv(&opts, false).unwrap()[0]),
        installed
    );
}

#[test]
fn build_argv_java_path_wins_over_installed_java() {
    let dir = TempDir::new("argv_java_path_wins");
    let paths = make_paths_with_json(&dir, minimal_version_json());
    install_fake_java(&dir);
    let opts = LaunchOptions {
        runtime_path: Some(dir.join("runtime").to_str().unwrap().into()),
        java_path: Some("/opt/jdk/bin/java".into()),
        ..options_for(&paths)
    };

    assert_eq!(build_argv(&opts, false).unwrap()[0], "/opt/jdk/bin/java");
}

#[test]
fn build_argv_uses_java_path() {
    let dir = TempDir::new("argv_java");
    let paths = make_paths_with_json(&dir, minimal_version_json());
    let opts = LaunchOptions {
        java_path: Some("/opt/jdk/bin/java".into()),
        ..options_for(&paths)
    };

    let argv = build_argv(&opts, false).unwrap();
    assert_eq!(argv[0], "/opt/jdk/bin/java");
}

#[test]
fn build_argv_empty_java_path_uses_path_java() {
    let dir = TempDir::new("argv_empty_java");
    let paths = make_paths_with_json(&dir, minimal_version_json());
    let opts = LaunchOptions {
        java_path: Some(String::new()),
        ..options_for(&paths)
    };

    let argv = build_argv(&opts, false).unwrap();
    assert_eq!(argv[0], "java");
}

#[test]
fn build_command_quotes_java_path_with_spaces() {
    let dir = TempDir::new("command_java");
    let paths = make_paths_with_json(&dir, minimal_version_json());
    let opts = LaunchOptions {
        java_path: Some("C:/Program Files/jdk/bin/java".into()),
        ..options_for(&paths)
    };

    let cmd = build_command(&opts, false).unwrap();
    assert!(
        cmd.starts_with("\"C:/Program Files/jdk/bin/java\" "),
        "got: {cmd}"
    );
    assert!(cmd.contains("-Xmx1G"));
}

#[tokio::test]
async fn run_client_missing_version_json_errors() {
    let dir = TempDir::new("run_client_missing");
    let paths = make_paths_with_json(&dir, minimal_version_json());
    fs::remove_file(&paths.version_json).unwrap();

    let err = run_client(&options_for(&paths)).await.unwrap_err();
    assert!(err.contains("client json not found"), "got: {err}");
}

#[tokio::test]
async fn spawn_client_missing_version_json_errors() {
    let dir = TempDir::new("spawn_missing");
    let paths = make_paths_with_json(&dir, minimal_version_json());
    fs::remove_file(&paths.version_json).unwrap();

    let err = rmlib::core::run::spawn_client(&options_for(&paths), true)
        .await
        .err()
        .unwrap();
    assert!(err.contains("client json not found"), "got: {err}");
}

#[tokio::test]
async fn spawn_client_puts_sounds_into_the_game_directory() {
    for (index, copied) in [("pre-1.6", true), ("legacy", false)] {
        let dir = TempDir::new("spawn_sounds");
        let mut version = minimal_version_json();
        version["assets"] = json!(index);
        version["assetIndex"] = json!({ "id": index });
        let paths = make_paths_with_json(&dir, version);
        dir.write(
            &format!("assets/indexes/{index}.json"),
            br#"{"objects":{"music/calm1.ogg":{"hash":"aa11"}}}"#,
        );
        dir.write("assets/objects/aa/aa11", b"sound");
        let mut opts = options_for(&paths);
        opts.java_path = Some(dir.join("no-such-java").to_string_lossy().into_owned());

        assert!(rmlib::core::run::spawn_client(&opts, true).await.is_err());

        let sound = dir.join("game/resources/music/calm1.ogg");
        assert_eq!(sound.is_file(), copied, "{index}");
    }
}

#[tokio::test]
async fn spawn_client_missing_java_errors() {
    let dir = TempDir::new("spawn_no_java");
    let paths = make_paths_with_json(&dir, minimal_version_json());
    let mut opts = options_for(&paths);
    opts.java_path = Some(dir.join("no-such-java").to_string_lossy().into_owned());

    let err = rmlib::core::run::spawn_client(&opts, false)
        .await
        .err()
        .unwrap();
    assert!(err.contains("failed to execute java process"), "got: {err}");
}

#[tokio::test]
async fn run_client_to_log_failed_launch_keeps_the_old_log() {
    let dir = TempDir::new("log_no_java");
    let paths = make_paths_with_json(&dir, minimal_version_json());
    let mut opts = options_for(&paths);
    opts.java_path = Some(dir.join("no-such-java").to_string_lossy().into_owned());
    let log = dir.write("latest.log", b"last game");

    let err = rmlib::core::run::run_client_to_log(&opts, &log)
        .await
        .unwrap_err();

    assert!(err.contains("failed to execute java process"), "got: {err}");
    assert_eq!(fs::read(&log).unwrap(), b"last game");
}

#[tokio::test]
async fn run_client_to_log_expands_the_home_directory() {
    let dir = TempDir::new("log_home");
    let paths = make_paths_with_json(&dir, minimal_version_json());
    let mut opts = options_for(&paths);
    opts.java_path = Some(dir.join("no-such-java").to_string_lossy().into_owned());
    let _home = common::HomeGuard::new(&dir.join("home"));

    let log = std::path::Path::new("~/logs/latest.log");
    assert!(
        rmlib::core::run::run_client_to_log(&opts, log)
            .await
            .is_err()
    );

    assert!(dir.join("home/logs").is_dir());
    assert!(!std::path::Path::new("~").exists());
}
