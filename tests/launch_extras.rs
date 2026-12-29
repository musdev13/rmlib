mod common;

use common::TempDir;
use rmlib::core::run::{
    LaunchExtras, LaunchOptions, QuickPlay, Resolution, build_argv, build_argv_with, check_rules,
    check_rules_with_features, dto::LaunchContext,
};

const MODERN: &str = r#"{"mainClass":"Main","libraries":[],"arguments":{"jvm":[],"game":[
    "--username","${auth_player_name}",
    {"rules":[{"action":"allow","features":{"is_demo_user":true}}],"value":"--demo"},
    {"rules":[{"action":"allow","features":{"has_custom_resolution":true}}],
     "value":["--width","${resolution_width}","--height","${resolution_height}"]},
    {"rules":[{"action":"allow","features":{"has_quick_plays_support":true}}],
     "value":["--quickPlayPath","${quickPlayPath}"]},
    {"rules":[{"action":"allow","features":{"is_quick_play_singleplayer":true}}],
     "value":["--quickPlaySingleplayer","${quickPlaySingleplayer}"]},
    {"rules":[{"action":"allow","features":{"is_quick_play_multiplayer":true}}],
     "value":["--quickPlayMultiplayer","${quickPlayMultiplayer}"]},
    {"rules":[{"action":"allow","features":{"is_quick_play_realms":true}}],
     "value":["--quickPlayRealms","${quickPlayRealms}"]}
]}}"#;

const OLD: &str =
    r#"{"mainClass":"Main","libraries":[],"minecraftArguments":"--username ${auth_player_name}"}"#;

fn options(tmp: &TempDir, json: &str) -> LaunchOptions {
    tmp.write("versions/v/v.json", json.as_bytes());
    let path = |p: &str| tmp.join(p).to_string_lossy().into_owned();
    LaunchOptions {
        version_id: "v".into(),
        username: "Alex".into(),
        versions_path: path("versions"),
        assets_path: path("assets"),
        libs_path: path("libs"),
        game_path: path("game"),
        custom_game_args: vec!["--mine".into()],
        ..Default::default()
    }
}

/// The game arguments: everything after the main class.
fn game(options: &LaunchOptions, extras: &LaunchExtras) -> Vec<String> {
    let argv = build_argv_with(options, extras, false).unwrap();
    let main = argv.iter().position(|a| a == "Main").unwrap();
    argv[main + 1..].to_vec()
}

#[test]
fn without_extras_the_command_is_unchanged() {
    let tmp = TempDir::new("extras_none");
    for json in [MODERN, OLD] {
        let options = options(&tmp, json);
        let native = tmp.join("libs").join("natives").join("v");
        let expected = [
            "java".to_string(),
            "-Xmx2G".into(),
            format!("-Djava.library.path={}", native.display()),
            "-cp".into(),
            String::new(),
            "Main".into(),
            "--username".into(),
            "Alex".into(),
            "--mine".into(),
        ];
        assert_eq!(build_argv(&options, false).unwrap(), expected);
        let extras = LaunchExtras::default();
        assert_eq!(build_argv_with(&options, &extras, false).unwrap(), expected);
    }
}

#[test]
fn modern_versions_use_their_own_arguments() {
    let tmp = TempDir::new("extras_modern");
    let options = options(&tmp, MODERN);
    let mut extras = LaunchExtras::default();
    extras.resolution = Some(Resolution {
        width: 800,
        height: 600,
    });
    extras.quick_play = Some(QuickPlay::Multiplayer("example.org:2".parse().unwrap()));
    assert_eq!(
        game(&options, &extras),
        [
            "--username",
            "Alex",
            "--width",
            "800",
            "--height",
            "600",
            "--quickPlayMultiplayer",
            "example.org:2",
            "--mine"
        ]
    );

    let mut extras = LaunchExtras::default();
    extras.quick_play = Some(QuickPlay::Singleplayer("My World".into()));
    extras.demo = true;
    extras.quick_play_log = Some("log.json".into());
    assert_eq!(
        game(&options, &extras),
        [
            "--username",
            "Alex",
            "--demo",
            "--quickPlayPath",
            "log.json",
            "--quickPlaySingleplayer",
            "My World",
            "--mine"
        ]
    );
}

#[test]
fn old_versions_fall_back_or_explain() {
    let tmp = TempDir::new("extras_old");
    let options = options(&tmp, OLD);
    let mut extras = LaunchExtras::default();
    extras.resolution = Some(Resolution {
        width: 800,
        height: 600,
    });
    extras.quick_play = Some(QuickPlay::Multiplayer("example.org".parse().unwrap()));
    assert_eq!(
        game(&options, &extras),
        [
            "--username",
            "Alex",
            "--width",
            "800",
            "--height",
            "600",
            "--server",
            "example.org",
            "--port",
            "25565",
            "--mine"
        ]
    );
    extras.quick_play = Some(QuickPlay::Singleplayer("World".into()));
    let error = build_argv_with(&options, &extras, false).unwrap_err();
    assert!(error.contains("1.20"), "{error}");
}

#[test]
fn feature_rules_match_every_named_feature() {
    let context = LaunchContext {
        my_os: "linux".into(),
        my_arch: "64".into(),
        placeholders: Default::default(),
    };
    let rules = serde_json::json!([
        {"action": "allow", "features": {"is_demo_user": true, "has_custom_resolution": true}}
    ]);
    let rules = rules.as_array().unwrap();
    assert!(!check_rules(rules, &context));
    assert!(!check_rules_with_features(
        rules,
        &context,
        &["is_demo_user"]
    ));
    assert!(check_rules_with_features(
        rules,
        &context,
        &["is_demo_user", "has_custom_resolution"]
    ));
    let other_os = serde_json::json!([
        {"action": "allow", "os": {"name": "windows"}, "features": {"is_demo_user": true}}
    ]);
    assert!(!check_rules_with_features(
        other_os.as_array().unwrap(),
        &context,
        &["is_demo_user"]
    ));
}

#[cfg(unix)]
#[test]
fn a_wrapper_stands_before_java_and_variables_before_the_command() {
    let tmp = TempDir::new("extras_wrapper");
    let options = options(&tmp, MODERN);
    let mut extras = LaunchExtras::default();
    extras.wrapper = Some(vec!["env".into(), "A B".into()]);
    extras.env = vec![("X_1".into(), "a b$c".into()), ("Y".into(), String::new())];
    let argv = build_argv_with(&options, &extras, false).unwrap();
    assert_eq!(argv[..3], ["env", "A B", "java"]);
    let command = rmlib::core::run::build_command_with(&options, &extras, true).unwrap();
    assert!(
        command.starts_with("X_1=\"a b\\$c\" Y=\"\" env \"A B\" java "),
        "{command}"
    );

    extras.wrapper = Some(vec!["rmlib-no-such-wrapper".into()]);
    let error = build_argv_with(&options, &extras, false).unwrap_err();
    assert!(error.contains("wrapper"), "{error}");

    extras.wrapper = None;
    for name in ["", "1X", "A-B", "A B", "A=B"] {
        extras.env = vec![(name.into(), "1".into())];
        assert!(build_argv_with(&options, &extras, false).is_err(), "{name}");
    }
}

#[test]
#[cfg(all(unix, feature = "ingame"))]
fn the_menu_agent_joins_the_one_of_authlib_injector() {
    let tmp = TempDir::new("extras_menu");
    tmp.write("jdk/bin/java", b"");
    tmp.write("jdk/release", b"JAVA_VERSION=\"17.0.1\"\n");
    tmp.write("libs/authlib-injector.jar", b"x");
    let mut options = options(&tmp, OLD);
    options.java_path = Some(tmp.join("jdk/bin/java").to_string_lossy().into_owned());
    options.ely = true;
    let agents = |extras: &LaunchExtras, options: &LaunchOptions| {
        let argv = build_argv_with(options, extras, false).unwrap();
        argv.into_iter()
            .filter(|a| a.starts_with("-javaagent:"))
            .collect::<Vec<_>>()
    };
    let mut extras = LaunchExtras::default();
    assert_eq!(agents(&extras, &options).len(), 1);
    extras.menu.enabled = Some(true);
    extras.menu.hotkey = Some("f8".into());
    let both = agents(&extras, &options);
    assert_eq!(both.len(), 2);
    assert!(both[0].ends_with("authlib-injector.jar=ely.by"), "{both:?}");
    assert!(both[1].ends_with("rml-ingame.jar=hotkey=f8"), "{both:?}");

    tmp.write("jdk/release", b"JAVA_VERSION=\"1.7.0_80\"\n");
    assert_eq!(agents(&extras, &options).len(), 1);
}
