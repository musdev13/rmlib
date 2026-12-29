#![cfg(feature = "profiles")]

mod common;

use std::fs;

use common::{HomeGuard, TempDir};
use rmlib::core::secret::is_encrypted;
use rmlib::extra::profiles::{
    AccountWarning, DefaultAccount, InstanceConfig, Profile, ProfileError, ProfileKind,
    add_offline_player_at, clear_default_account_at, default_account_at, delete_profile_at,
    find_profile, instance_default_path, list_profiles_at, load_instance, load_profile_at,
    offline_players_at, profile_path_at, profiles_dir_at, refresh_ms_profile_at,
    remove_offline_player_at, save_instance, save_profile_at, set_default_account_at,
};

// 2100-01-01
const FAR_FUTURE: u64 = 4_102_444_800;

fn sample(kind: ProfileKind) -> Profile {
    match kind {
        ProfileKind::Ely => Profile {
            username: "Musek".to_string(),
            uuid: Some("ely-uuid".to_string()),
            access_token: "ely-access".to_string(),
            client_token: Some("ely-client".to_string()),
            xuid: None,
            has_license: None,
            refresh_token: None,
            expires_at: Some(FAR_FUTURE),
        },
        ProfileKind::Ms => Profile {
            username: "Musek".to_string(),
            uuid: Some("ms-uuid".to_string()),
            access_token: "ms-access".to_string(),
            client_token: None,
            xuid: Some("ms-xuid".to_string()),
            has_license: Some(true),
            refresh_token: Some("ms-refresh".to_string()),
            expires_at: Some(FAR_FUTURE),
        },
    }
}

#[test]
fn profile_path_layout() {
    let home = TempDir::new("prof_path");
    let _guard = HomeGuard::new(home.path());

    let p = profile_path_at(None, ProfileKind::Ely, "Musek").unwrap();
    assert_eq!(
        p,
        home.path()
            .join("rml")
            .join("auth")
            .join("profiles")
            .join("ely")
            .join("Musek.json")
    );
}

#[test]
fn profiles_dir_respects_kind() {
    let home = TempDir::new("prof_dir_kind");
    let _guard = HomeGuard::new(home.path());

    let ely = profiles_dir_at(None, ProfileKind::Ely).unwrap();
    let ms = profiles_dir_at(None, ProfileKind::Ms).unwrap();
    assert!(ely.ends_with("profiles/ely"));
    assert!(ms.ends_with("profiles/ms"));
}

#[test]
fn save_load_roundtrip_ely() {
    let home = TempDir::new("prof_roundtrip_ely");
    let _guard = HomeGuard::new(home.path());

    let profile = sample(ProfileKind::Ely);
    let path = save_profile_at(None, ProfileKind::Ely, &profile).unwrap();
    assert!(path.exists());

    let loaded = load_profile_at(None, ProfileKind::Ely, "Musek")
        .unwrap()
        .expect("profile");
    assert_eq!(loaded, profile);
}

#[test]
fn save_load_roundtrip_ms() {
    let home = TempDir::new("prof_roundtrip_ms");
    let _guard = HomeGuard::new(home.path());

    let profile = sample(ProfileKind::Ms);
    save_profile_at(None, ProfileKind::Ms, &profile).unwrap();
    let loaded = load_profile_at(None, ProfileKind::Ms, "Musek")
        .unwrap()
        .expect("profile");
    assert_eq!(loaded, profile);
}

#[test]
fn ely_and_ms_are_separate() {
    let home = TempDir::new("prof_separate");
    let _guard = HomeGuard::new(home.path());

    save_profile_at(None, ProfileKind::Ely, &sample(ProfileKind::Ely)).unwrap();
    assert!(
        load_profile_at(None, ProfileKind::Ms, "Musek")
            .unwrap()
            .is_none()
    );
}

#[test]
fn load_missing_returns_none() {
    let home = TempDir::new("prof_missing");
    let _guard = HomeGuard::new(home.path());

    assert!(
        load_profile_at(None, ProfileKind::Ely, "Nobody")
            .unwrap()
            .is_none()
    );
}

#[test]
fn delete_removes_only_target() {
    let home = TempDir::new("prof_delete");
    let _guard = HomeGuard::new(home.path());

    save_profile_at(None, ProfileKind::Ely, &sample(ProfileKind::Ely)).unwrap();
    let other = Profile {
        username: "Other".to_string(),
        ..sample(ProfileKind::Ely)
    };
    save_profile_at(None, ProfileKind::Ely, &other).unwrap();

    delete_profile_at(None, ProfileKind::Ely, "Musek").unwrap();
    assert!(
        load_profile_at(None, ProfileKind::Ely, "Musek")
            .unwrap()
            .is_none()
    );
    assert!(
        load_profile_at(None, ProfileKind::Ely, "Other")
            .unwrap()
            .is_some()
    );
}

#[test]
fn delete_missing_is_ok() {
    let home = TempDir::new("prof_delete_missing");
    let _guard = HomeGuard::new(home.path());

    delete_profile_at(None, ProfileKind::Ely, "Ghost").unwrap();
}

#[test]
fn list_sorted_and_filtered() {
    let home = TempDir::new("prof_list");
    let _guard = HomeGuard::new(home.path());

    for name in ["bob", "alice", "carol"] {
        let profile = Profile {
            username: name.to_string(),
            ..sample(ProfileKind::Ms)
        };
        save_profile_at(None, ProfileKind::Ms, &profile).unwrap();
    }
    let dir = profiles_dir_at(None, ProfileKind::Ms).unwrap();
    fs::write(dir.join("notjson.txt"), b"x").unwrap();

    let list = list_profiles_at(None, ProfileKind::Ms).unwrap();
    assert_eq!(list, vec!["alice", "bob", "carol"]);
}

#[test]
fn list_empty_when_dir_absent() {
    let home = TempDir::new("prof_list_absent");
    let _guard = HomeGuard::new(home.path());

    assert!(list_profiles_at(None, ProfileKind::Ely).unwrap().is_empty());
}

#[test]
fn custom_auth_dir_is_used() {
    let home = TempDir::new("prof_custom_dir");
    let _guard = HomeGuard::new(home.path());

    let custom = home.join("custom_auth");
    save_profile_at(Some(&custom), ProfileKind::Ms, &sample(ProfileKind::Ms)).unwrap();

    let expected = custom.join("profiles").join("ms").join("Musek.json");
    assert!(expected.exists());
    assert!(
        !home
            .path()
            .join("rml")
            .join("auth")
            .join("profiles")
            .exists()
    );

    let loaded = load_profile_at(Some(&custom), ProfileKind::Ms, "Musek")
        .unwrap()
        .expect("profile");
    assert_eq!(loaded.access_token, "ms-access");
}

#[test]
fn rejects_path_traversal() {
    let home = TempDir::new("prof_traversal");
    let _guard = HomeGuard::new(home.path());

    for bad in ["../evil", "a/b", "a\\b", "..", "."] {
        let err = profile_path_at(None, ProfileKind::Ely, bad).unwrap_err();
        assert!(matches!(err, ProfileError::Io(_)), "username {bad:?}");
    }
    let colon = profile_path_at(None, ProfileKind::Ely, "a:b");
    assert_eq!(colon.is_err(), cfg!(windows));
}

#[test]
fn corrupt_profile_is_json_error() {
    let home = TempDir::new("prof_corrupt");
    let _guard = HomeGuard::new(home.path());

    let path = profile_path_at(None, ProfileKind::Ely, "Musek").unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"not json").unwrap();

    let err = load_profile_at(None, ProfileKind::Ely, "Musek").unwrap_err();
    assert!(matches!(err, ProfileError::Json(_)));
}

#[test]
fn profile_kind_dir_names() {
    assert_eq!(ProfileKind::Ely.as_dir(), "ely");
    assert_eq!(ProfileKind::Ms.as_dir(), "ms");
}

#[test]
fn profile_serde_omits_optional_none() {
    let value = serde_json::to_value(Profile {
        username: "u".to_string(),
        uuid: None,
        access_token: "t".to_string(),
        client_token: None,
        xuid: None,
        has_license: None,
        refresh_token: None,
        expires_at: None,
    })
    .unwrap();
    assert_eq!(value["username"], "u");
    assert_eq!(value["access_token"], "t");
    assert!(value.get("uuid").is_none());
    assert!(value.get("client_token").is_none());
    assert!(value.get("refresh_token").is_none());
    assert!(value.get("expires_at").is_none());
}

#[test]
fn profile_without_refresh_fields_loads() {
    let home = TempDir::new("prof_old_format");
    let _guard = HomeGuard::new(home.path());

    let path = profile_path_at(None, ProfileKind::Ms, "Musek").unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        br#"{"username":"Musek","uuid":"u","access_token":"tok","xuid":"x","has_license":true}"#,
    )
    .unwrap();

    let loaded = load_profile_at(None, ProfileKind::Ms, "Musek")
        .unwrap()
        .expect("profile");
    assert_eq!(loaded.access_token, "tok");
    assert!(loaded.refresh_token.is_none());
    assert!(loaded.expires_at.is_none());
}

#[test]
fn profile_refresh_fields_are_saved() {
    let home = TempDir::new("prof_refresh_fields");
    let _guard = HomeGuard::new(home.path());

    save_profile_at(None, ProfileKind::Ms, &sample(ProfileKind::Ms)).unwrap();
    let saved = load_profile_at(None, ProfileKind::Ms, "Musek")
        .unwrap()
        .expect("profile");
    assert_eq!(saved.refresh_token.as_deref(), Some("ms-refresh"));
    assert_eq!(saved.expires_at, Some(FAR_FUTURE));
}

#[tokio::test]
async fn a_profile_of_another_computer_can_be_replaced_and_deleted() {
    let dir = TempDir::new("prof_foreign");
    let auth = Some(dir.path());
    let foreign = br#"{"encrypted":"elsewhere","data":"AAAA"}"#;
    for kind in [ProfileKind::Ms, ProfileKind::Ely] {
        let file = format!("profiles/{}/Musek.json", kind.as_dir());
        dir.write(&file, foreign);
        assert_eq!(list_profiles_at(auth, kind).unwrap(), ["Musek"]);
        let mut warnings = Vec::new();
        let found = find_profile(auth, kind, "Musek", true, |w| warnings.push(w)).await;
        assert!(found.is_none());
        let [AccountWarning::LoadFailed { error, .. }] = &warnings[..] else {
            panic!("{warnings:?}");
        };
        assert!(matches!(error, ProfileError::Unreadable(_)), "{error:?}");
        assert!(error.to_string().ends_with("sign in again"), "{error}");

        save_profile_at(auth, kind, &sample(kind)).unwrap();
        assert_eq!(
            load_profile_at(auth, kind, "Musek").unwrap(),
            Some(sample(kind))
        );
        dir.write(&file, foreign);
        delete_profile_at(auth, kind, "Musek").unwrap();
        assert!(list_profiles_at(auth, kind).unwrap().is_empty());
    }
}

#[tokio::test]
async fn an_open_profile_is_reported() {
    let dir = TempDir::new("prof_open");
    let auth = Some(dir.path());
    let text = serde_json::to_vec(&sample(ProfileKind::Ely)).unwrap();
    let path = dir.write("profiles/ely/Musek.json", &text);
    // While somebody else holds it, reading does not encrypt the file
    let lock = fs::File::create(path.with_file_name("logins.lock")).unwrap();
    lock.lock().unwrap();
    let mut warnings = Vec::new();
    let mut find = async || {
        warnings.clear();
        find_profile(auth, ProfileKind::Ely, "Musek", true, |w| warnings.push(w))
            .await
            .unwrap();
        warnings.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    let found = find().await;
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("Musek is not encrypted"), "{}", found[0]);
    drop(lock);
    if cfg!(windows) {
        assert!(find().await.is_empty());
        assert!(is_encrypted(&path).unwrap());
    }
}

#[tokio::test]
async fn refresh_ms_fresh_profile_is_returned_as_is() {
    let dir = TempDir::new("prof_refresh_fresh");

    let profile = sample(ProfileKind::Ms);
    let path = save_profile_at(Some(dir.path()), ProfileKind::Ms, &profile).unwrap();
    let before = fs::read_to_string(&path).unwrap();

    let refreshed = refresh_ms_profile_at(Some(dir.path()), "Musek")
        .await
        .unwrap();
    assert_eq!(refreshed, profile);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
}

#[tokio::test]
async fn refresh_ms_expired_without_refresh_token_errors() {
    let dir = TempDir::new("prof_refresh_no_token");

    let profile = Profile {
        refresh_token: None,
        expires_at: Some(0),
        ..sample(ProfileKind::Ms)
    };
    let path = save_profile_at(Some(dir.path()), ProfileKind::Ms, &profile).unwrap();
    let before = fs::read_to_string(&path).unwrap();

    let err = refresh_ms_profile_at(Some(dir.path()), "Musek")
        .await
        .unwrap_err();
    assert!(matches!(err, ProfileError::NoRefreshToken), "got: {err}");
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
}

#[tokio::test]
async fn refresh_ms_old_profile_without_refresh_token_errors() {
    let dir = TempDir::new("prof_refresh_old");

    let profile = Profile {
        refresh_token: None,
        expires_at: None,
        ..sample(ProfileKind::Ms)
    };
    save_profile_at(Some(dir.path()), ProfileKind::Ms, &profile).unwrap();

    let err = refresh_ms_profile_at(Some(dir.path()), "Musek")
        .await
        .unwrap_err();
    assert!(matches!(err, ProfileError::NoRefreshToken), "got: {err}");
}

#[tokio::test]
async fn refresh_ms_missing_profile_errors() {
    let dir = TempDir::new("prof_refresh_missing");

    let err = refresh_ms_profile_at(Some(dir.path()), "Ghost")
        .await
        .unwrap_err();
    assert!(
        matches!(err, ProfileError::NotFound(ref name) if name == "Ghost"),
        "got: {err}"
    );
}

#[tokio::test]
async fn refresh_ms_ignores_ely_profile() {
    let dir = TempDir::new("prof_refresh_ely");

    save_profile_at(
        Some(dir.path()),
        ProfileKind::Ely,
        &sample(ProfileKind::Ely),
    )
    .unwrap();

    let err = refresh_ms_profile_at(Some(dir.path()), "Musek")
        .await
        .unwrap_err();
    assert!(matches!(err, ProfileError::NotFound(_)), "got: {err}");
}

#[tokio::test]
async fn refresh_ms_invalid_username_errors() {
    let dir = TempDir::new("prof_refresh_bad_name");

    let err = refresh_ms_profile_at(Some(dir.path()), "../evil")
        .await
        .unwrap_err();
    assert!(matches!(err, ProfileError::Io(_)), "got: {err}");
}

#[test]
fn profile_error_new_variants_display() {
    assert_eq!(
        ProfileError::NotFound("Ghost".to_string()).to_string(),
        "profile not found: Ghost"
    );
    assert_eq!(
        ProfileError::NoRefreshToken.to_string(),
        "profile has no refresh token"
    );

    let err = ProfileError::from(rmlib::core::auth::AuthError::DeviceCodeExpired);
    assert!(matches!(err, ProfileError::Auth(_)));
    assert_eq!(err.to_string(), "auth error: device code expired");
    assert!(std::error::Error::source(&err).is_some());
}

#[test]
fn instance_default_path_joins_rml_json() {
    let p = instance_default_path(std::path::Path::new("/game"));
    assert_eq!(p, std::path::PathBuf::from("/game/rml.json"));
}

#[test]
fn instance_save_load_roundtrip() {
    let home = TempDir::new("inst_roundtrip");
    let _guard = HomeGuard::new(home.path());

    let cfg = InstanceConfig {
        version_id: Some("26.3".to_string()),
        ram: Some("6G".to_string()),
        username: Some("Musek".to_string()),
        ely: Some(true),
        betafix: None,
        profile: Some(true),
        jvm_args: Some("-Xmx6G".to_string()),
        game_args: None,
        versions: Some(std::path::PathBuf::from("/v")),
        assets: None,
        libs: None,
        game_path: Some(std::path::PathBuf::from("./game")),
        spawn_path: None,
        java: None,
        fabric: Some("0.20.1".to_string()),
        quilt: None,
        neoforge: None,
        forge: None,
        auth_path: None,
    };
    let path = home.join("rml.json");
    save_instance(&path, &cfg).unwrap();
    let loaded = load_instance(&path).unwrap();
    assert_eq!(loaded, cfg);
}

#[test]
fn instance_json_skips_none() {
    let cfg = InstanceConfig {
        version_id: Some("26.3".to_string()),
        ram: None,
        username: None,
        ely: Some(false),
        betafix: None,
        profile: None,
        jvm_args: None,
        game_args: None,
        versions: None,
        assets: None,
        libs: None,
        game_path: None,
        spawn_path: None,
        java: None,
        fabric: None,
        quilt: None,
        neoforge: None,
        forge: None,
        auth_path: None,
    };
    let value = serde_json::to_value(&cfg).unwrap();
    assert_eq!(value["version_id"], "26.3");
    assert_eq!(value["ely"], false);
    assert!(value.get("ram").is_none());
    assert!(value.get("username").is_none());
    assert!(value.get("quilt").is_none());
}

#[test]
fn the_quilt_loader_is_stored_and_cleared() {
    let mut cfg: InstanceConfig =
        serde_json::from_str(r#"{"version_id":"1.21.1","quilt":"0.29.2"}"#).unwrap();
    assert_eq!(cfg.quilt.as_deref(), Some("0.29.2"));
    assert!(cfg.has_loader());
    assert_eq!(serde_json::to_value(&cfg).unwrap()["quilt"], "0.29.2");
    cfg.clear_loader();
    assert!(!cfg.has_loader());
}

#[test]
fn the_forge_loader_is_stored_and_cleared() {
    let mut cfg: InstanceConfig =
        serde_json::from_str(r#"{"version_id":"1.20.1","forge":"47.4.32"}"#).unwrap();
    assert_eq!(cfg.forge.as_deref(), Some("47.4.32"));
    assert!(cfg.has_loader());
    assert_eq!(serde_json::to_value(&cfg).unwrap()["forge"], "47.4.32");
    cfg.clear_loader();
    assert!(!cfg.has_loader());
}

#[test]
fn instance_sparse_json_loads() {
    let raw = r#"{"version_id":"1.21.1","fabric":"0.16.0"}"#;
    let cfg: InstanceConfig = serde_json::from_str(raw).unwrap();
    assert_eq!(cfg.version_id.as_deref(), Some("1.21.1"));
    assert_eq!(cfg.fabric.as_deref(), Some("0.16.0"));
    assert!(cfg.ram.is_none());
}

#[test]
fn instance_load_missing_errors() {
    let home = TempDir::new("inst_missing");
    let _guard = HomeGuard::new(home.path());

    let path = home.join("nope.json");
    assert!(matches!(load_instance(&path), Err(ProfileError::Io(_))));
}

#[test]
fn instance_corrupt_json_errors() {
    let home = TempDir::new("inst_corrupt");
    let _guard = HomeGuard::new(home.path());

    let path = home.write("bad.json", b"not json");
    assert!(matches!(load_instance(&path), Err(ProfileError::Json(_))));
}

#[test]
fn instance_merge_fills_only_missing() {
    let mut base = InstanceConfig {
        version_id: Some("cli".to_string()),
        ram: None,
        ..Default::default()
    };
    let other = InstanceConfig {
        version_id: Some("file".to_string()),
        ram: Some("4G".to_string()),
        username: Some("FromFile".to_string()),
        ..Default::default()
    };
    base.merge_missing_from(&other);
    assert_eq!(base.version_id.as_deref(), Some("cli"));
    assert_eq!(base.ram.as_deref(), Some("4G"));
    assert_eq!(base.username.as_deref(), Some("FromFile"));
}

#[test]
fn default_account_and_offline_names() {
    let dir = TempDir::new("prof_default");
    let auth = Some(dir.path());
    assert_eq!(default_account_at(auth).unwrap(), None);
    assert!(offline_players_at(auth).unwrap().is_empty());
    clear_default_account_at(auth).unwrap();
    assert!(!dir.path().join("accounts.json").exists());

    for bad in ["", "..", "a/b"] {
        assert!(add_offline_player_at(auth, bad).is_err(), "{bad:?}");
        let account = DefaultAccount::Offline {
            username: bad.into(),
        };
        assert!(set_default_account_at(auth, &account).is_err(), "{bad:?}");
    }
    let saved = DefaultAccount::Profile {
        kind: ProfileKind::Ms,
        username: "Musek".into(),
    };
    assert!(matches!(
        set_default_account_at(auth, &saved),
        Err(ProfileError::NotFound(_))
    ));

    for name in ["Steve", "Alex", "Steve"] {
        add_offline_player_at(auth, name).unwrap();
    }
    assert_eq!(offline_players_at(auth).unwrap(), ["Steve", "Alex"]);
    let steve = DefaultAccount::Offline {
        username: "Steve".into(),
    };
    set_default_account_at(auth, &steve).unwrap();
    assert!(remove_offline_player_at(auth, "Steve").unwrap());
    assert!(!remove_offline_player_at(auth, "Steve").unwrap());
    assert_eq!(default_account_at(auth).unwrap(), None);

    save_profile_at(auth, ProfileKind::Ms, &sample(ProfileKind::Ms)).unwrap();
    set_default_account_at(auth, &saved).unwrap();
    // Another kind with the same name is not the default
    delete_profile_at(auth, ProfileKind::Ely, "Musek").unwrap();
    assert_eq!(default_account_at(auth).unwrap(), Some(saved));
    delete_profile_at(auth, ProfileKind::Ms, "Musek").unwrap();
    assert_eq!(default_account_at(auth).unwrap(), None);
    assert_eq!(offline_players_at(auth).unwrap(), ["Alex"]);
}

#[test]
fn a_default_account_does_not_override_settings() {
    let offline = DefaultAccount::Offline {
        username: "Steve".into(),
    };
    let ely = DefaultAccount::Profile {
        kind: ProfileKind::Ely,
        username: "Musek".into(),
    };
    let apply = |account: &DefaultAccount, mut config: InstanceConfig| {
        config.apply_default_account(account);
        (config.username, config.profile, config.ely)
    };
    let empty = InstanceConfig::default;
    let some = |name: &str| Some(name.to_string());
    assert_eq!(apply(&offline, empty()), (some("Steve"), None, None));
    assert_eq!(
        apply(&ely, empty()),
        (some("Musek"), Some(true), Some(true))
    );

    let named = InstanceConfig {
        username: some("Own"),
        ..empty()
    };
    assert_eq!(apply(&ely, named), (some("Own"), None, None));
    let saved_only = InstanceConfig {
        profile: Some(true),
        ..empty()
    };
    assert_eq!(apply(&offline, saved_only), (None, Some(true), None));
    let no_profile = InstanceConfig {
        profile: Some(false),
        ..empty()
    };
    assert_eq!(apply(&ely, no_profile), (None, Some(false), None));
    let microsoft = InstanceConfig {
        ely: Some(false),
        ..empty()
    };
    assert_eq!(apply(&ely, microsoft), (None, None, Some(false)));
}

#[test]
fn saving_an_instance_keeps_other_keys() {
    let home = TempDir::new("inst_keys");
    let path = home.join("rml.json");
    std::fs::write(&path, r#"{"ram":"6G","wrapper":"gamemoderun","note":"x"}"#).unwrap();
    let cfg = InstanceConfig {
        username: Some("Steve".into()),
        ..Default::default()
    };
    save_instance(&path, &cfg).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let expected = serde_json::json!({"username": "Steve", "wrapper": "gamemoderun", "note": "x"});
    assert_eq!(saved, expected);
}
