mod common;

use std::path::Path;

use common::TempDir;
use rmlib::core::run::{LaunchOptions, build_argv, launch_files, missing_libraries};

/// With the separators of the system, as the library gives them.
fn text(path: &Path) -> String {
    let path = std::path::absolute(path).unwrap();
    path.to_string_lossy().into_owned()
}

/// An installed version `v` with its JAR and one library.
fn installed(tmp: &TempDir) -> LaunchOptions {
    tmp.write(
        "versions/v/v.json",
        br#"{"id":"v","mainClass":"Main","libraries":[{"name":"a:b:1"}],
            "arguments":{"jvm":[],"game":[]}}"#,
    );
    tmp.write("versions/v/v.jar", b"");
    tmp.write("libs/a/b/1/b-1.jar", b"");
    LaunchOptions {
        version_id: "v".into(),
        username: "Alex".into(),
        versions_path: text(&tmp.join("versions")),
        assets_path: text(&tmp.join("assets")),
        libs_path: text(&tmp.join("libs")),
        game_path: text(&tmp.join("game")),
        ..Default::default()
    }
}

fn classpath(opts: &LaunchOptions) -> Vec<String> {
    let argv = build_argv(opts, true).unwrap();
    let at = argv.iter().position(|a| a == "-cp").unwrap();
    std::env::split_paths(&argv[at + 1])
        .map(|p| text(&p))
        .collect()
}

#[test]
fn launch_files_name_the_version() {
    let tmp = TempDir::new("files_id");
    let named = text(&tmp.write("in/file.json", br#"{"id":"from-json"}"#));
    let unnamed = text(&tmp.write("in/stem.json", b"{}"));
    let id = |version, json: &str| launch_files(version, Some(json), None).map(|f| f.version_id);
    assert_eq!(id(Some("given"), &named).unwrap(), "given");
    assert_eq!(id(None, &named).unwrap(), "from-json");
    assert_eq!(id(None, &unnamed).unwrap(), "stem");
    let bad = text(&tmp.write("in/bad.json", br#"{"id":"../up"}"#));
    assert!(id(None, &bad).unwrap_err().contains("invalid version id"));
}

#[test]
fn a_jar_alone_takes_the_json_beside_it() {
    let tmp = TempDir::new("files_beside");
    let jar = text(&tmp.write("in/my.jar", b""));
    let error = launch_files(None, None, Some(&jar)).unwrap_err();
    assert!(
        error.contains("my.json") && error.contains("--version-json"),
        "{error}"
    );
    let json = tmp.write("in/my.json", b"{}");
    let files = launch_files(None, None, Some(&jar)).unwrap();
    assert_eq!(files.version_id, "my");
    assert_eq!(files.version_json, Some(text(&json)));
    assert_eq!(files.client_jar, Some(jar.clone()));
    // With a version its own JSON is used
    let files = launch_files(Some("v"), None, Some(&jar)).unwrap();
    assert_eq!(files.version_json, None);
}

#[test]
fn files_must_be_there_and_become_absolute() {
    let tmp = TempDir::new("files_errors");
    let missing = text(&tmp.join("none.jar"));
    for error in [
        launch_files(Some("v"), None, Some(&missing)).unwrap_err(),
        launch_files(Some("v"), Some(&missing), None).unwrap_err(),
    ] {
        assert!(error.contains("none.jar"), "{error}");
    }
    let dir = text(tmp.path());
    let error = launch_files(Some("v"), None, Some(&dir)).unwrap_err();
    assert!(error.contains("not a file"), "{error}");
    // Tests run in the directory of the package
    let files = launch_files(Some("v"), None, Some("Cargo.toml")).unwrap();
    assert!(Path::new(&files.client_jar.unwrap()).is_absolute());

    let mut opts = installed(&tmp);
    opts.client_jar = Some(missing);
    assert!(build_argv(&opts, true).unwrap_err().contains("none.jar"));
}

#[test]
fn a_given_jar_takes_the_place_of_the_installed_one() {
    let tmp = TempDir::new("files_jar");
    let mut opts = installed(&tmp);
    let library = text(&tmp.join("libs").join("a/b/1/b-1.jar"));
    let vanilla = text(&tmp.join("versions").join("v").join("v.jar"));
    assert_eq!(classpath(&opts), [library.clone(), vanilla.clone()]);

    // A JSON without a JAR beside it keeps the installed one
    let json = tmp.write(
        "in/custom.json",
        br#"{"mainClass":"Other","inheritsFrom":"v"}"#,
    );
    opts.version_json = Some(text(&json));
    assert_eq!(classpath(&opts), [library.clone(), vanilla]);
    assert!(
        build_argv(&opts, true)
            .unwrap()
            .contains(&"Other".to_string())
    );

    let beside = text(&tmp.write("in/custom.jar", b""));
    assert_eq!(classpath(&opts), [library.clone(), beside]);

    let patched = text(&tmp.write("in/patched.jar", b""));
    opts.client_jar = Some(patched.clone());
    assert_eq!(classpath(&opts), [library, patched]);

    opts.neoforge_version = Some("21.0.0".into());
    assert!(build_argv(&opts, true).unwrap_err().contains("NeoForge"));
}

#[test]
fn a_jar_is_given_to_old_forge_only() {
    let tmp = TempDir::new("files_jar_forge");
    let mut opts = installed(&tmp);
    opts.client_jar = Some(text(&tmp.write("in/patched.jar", b"")));
    opts.forge_version = Some("1".into());
    for (version, refused) in [
        ("1.6.4", false),
        ("1.12.2", false),
        ("1.13", true),
        ("1.20.1", true),
        ("26.4.1", true),
    ] {
        opts.version_id = version.into();
        let json = br#"{"mainClass":"Main","libraries":[]}"#;
        tmp.write(&format!("versions/{version}/{version}.json"), json);
        tmp.write(
            &format!("versions/modloaders/forge/{version}/1.json"),
            br#"{"libraries":[]}"#,
        );
        let result = build_argv(&opts, true);
        assert_eq!(result.is_err(), refused, "{version} {result:?}");
        if let Err(error) = result {
            assert!(error.contains("1.13 and newer"), "{error}");
        }
    }
}

#[test]
fn a_given_json_inherits_from_the_installed_version() {
    let tmp = TempDir::new("files_inherits");
    let mut opts = installed(&tmp);
    // The same id as its parent
    opts.version_id = "v".into();
    let json = tmp.write("in/other.json", br#"{"id":"v","inheritsFrom":"v"}"#);
    opts.version_json = Some(text(&json));
    assert_eq!(classpath(&opts).len(), 2);
}

#[test]
fn missing_libraries_of_a_json_are_counted() {
    let tmp = TempDir::new("files_missing");
    let json = text(&tmp.write(
        "in/custom.json",
        br#"{"inheritsFrom":"v","libraries":[{"name":"a:b:1"},{"name":"c:d:2"}]}"#,
    ));
    let libs = text(&tmp.join("libs"));
    assert_eq!(missing_libraries(&json, &libs).unwrap(), 2);
    tmp.write("libs/a/b/1/b-1.jar", b"");
    assert_eq!(missing_libraries(&json, &libs).unwrap(), 1);
}

#[test]
fn an_old_version_does_not_start_without_its_protection() {
    let tmp = TempDir::new("files_log4shell");
    let opts = LaunchOptions {
        custom_jvm_args: vec!["-Dlog4j.configurationFile=own.xml".into()],
        ..installed(&tmp)
    };
    let with_log4j = |version: &str| {
        let json = r#"{"id":"v","mainClass":"Main","libraries":[
            {"name":"org.apache.logging.log4j:log4j-core:LOG4J"}]}"#;
        tmp.write(
            "versions/v/v.json",
            json.replace("LOG4J", version).as_bytes(),
        );
    };
    let args = || -> Vec<String> {
        let argv = build_argv(&opts, true).unwrap();
        argv.into_iter()
            .filter(|a| a.contains("log4j2") || a.contains("log4j.c"))
            .collect()
    };

    for (version, name) in [
        ("2.0-beta9", "log4j2_17-111.xml"),
        ("2.8.1", "log4j2_112-116.xml"),
    ] {
        with_log4j(version);
        let refused = || {
            let error = build_argv(&opts, true).unwrap_err();
            assert!(
                error.contains(name) && error.contains("Log4Shell"),
                "{error}"
            );
        };
        refused();
        // Log4j would only warn about a damaged one
        tmp.write(&format!("assets/log_configs/{name}"), b"<Configuration");
        refused();
    }
    with_log4j("2.14.1");
    // The last one counts
    let own = "-Dlog4j.configurationFile=own.xml";
    assert_eq!(args(), ["-Dlog4j2.formatMsgNoLookups=true", own]);
    with_log4j("2.17.0");
    assert_eq!(args(), [own]);
}
