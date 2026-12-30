#![cfg(feature = "core")]

mod common;

use std::fs;

use common::{HomeGuard, TempDir};
use rmlib::core::auth::{
    AuthError, DeviceCode, McProfile, MsTokens, clear_tokens, clear_tokens_at, get_data_at,
    load_tokens, load_tokens_at, save_tokens, save_tokens_at, tokens_file, tokens_file_at,
};
use rmlib::core::secret::is_encrypted;

fn sample_tokens() -> MsTokens {
    MsTokens {
        access_token: "access".to_string(),
        refresh_token: "refresh".to_string(),
        expires_in: Some(3600),
    }
}

fn ms_json(home: &TempDir) -> std::path::PathBuf {
    home.path().join("rml").join("auth").join("ms.json")
}

#[test]
fn tokens_file_uses_auth_path() {
    let home = TempDir::new("auth_tokens_file");
    let _guard = HomeGuard::new(home.path());

    let path = tokens_file().unwrap();
    assert_eq!(path, ms_json(&home));
}

#[test]
fn save_creates_file_in_auth_path() {
    let home = TempDir::new("auth_save");
    let _guard = HomeGuard::new(home.path());

    save_tokens(&sample_tokens()).unwrap();

    let f = ms_json(&home);
    assert!(f.exists(), "ms.json should be created");
    let text = fs::read_to_string(&f).unwrap();
    if is_encrypted(&f).unwrap() {
        assert!(!text.contains("access"), "{text}");
    } else {
        assert!(text.contains("\"access_token\": \"access\""));
        assert!(text.contains("\"refresh_token\": \"refresh\""));
    }
    assert!(!cfg!(windows) || is_encrypted(&f).unwrap());
}

#[test]
fn tokens_of_an_older_version_are_read() {
    let home = TempDir::new("auth_open_file");
    let _guard = HomeGuard::new(home.path());

    let f = home.write(
        "rml/auth/ms.json",
        br#"{"access_token":"access","refresh_token":"refresh","expires_in":3600}"#,
    );
    for _ in 0..2 {
        assert_eq!(load_tokens().unwrap(), Some(sample_tokens()));
        assert!(!cfg!(windows) || is_encrypted(&f).unwrap());
    }
}

#[tokio::test]
async fn tokens_of_another_computer_can_be_replaced() {
    let dir = TempDir::new("auth_foreign");
    let auth = Some(dir.path());
    let foreign = br#"{"encrypted":"elsewhere","data":"AAAA"}"#;

    let f = dir.write("ms.json", foreign);
    for error in [
        load_tokens_at(auth).unwrap_err(),
        get_data_at(auth).await.unwrap_err(),
    ] {
        assert!(matches!(error, AuthError::Unreadable(_)), "{error:?}");
        assert!(error.to_string().ends_with("sign in again"), "{error}");
    }
    assert_eq!(fs::read(&f).unwrap(), foreign);
    save_tokens_at(auth, &sample_tokens()).unwrap();
    assert_eq!(load_tokens_at(auth).unwrap(), Some(sample_tokens()));

    dir.write("ms.json", foreign);
    clear_tokens_at(auth).unwrap();
    assert!(load_tokens_at(auth).unwrap().is_none());
}

#[test]
fn is_encrypted_needs_a_file() {
    let dir = TempDir::new("auth_no_file");
    let error = is_encrypted(&dir.join("ms.json")).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn a_device_code_without_a_lifetime_is_accepted() {
    let device: DeviceCode = serde_json::from_str(
        r#"{"device_code":"d","user_code":"u","verification_uri":"v","interval":5}"#,
    )
    .unwrap();
    assert_eq!(device.expires_in, None);
}

#[test]
fn xbox_refusals_have_a_reason() {
    let known = [3, 5, 9, 10, 11, 12, 13, 14].map(|n| 2_148_916_224 + n);
    let mut reasons = known.map(|code| AuthError::Xbox(code).to_string());
    for reason in &reasons {
        assert!(!reason.contains("21489162"), "{reason}");
    }
    assert!(reasons[2].contains("no Xbox profile"));
    assert!(reasons[4].contains("not available in the country"));
    assert!(reasons[7].contains("child account"));
    reasons.sort();
    assert!(reasons.windows(2).all(|pair| pair[0] != pair[1]));
    let unknown = AuthError::Xbox(2_148_916_262).to_string();
    assert!(unknown.contains("2148916262"), "{unknown}");
}

#[test]
fn load_roundtrip() {
    let home = TempDir::new("auth_roundtrip");
    let _guard = HomeGuard::new(home.path());

    let tokens = sample_tokens();
    save_tokens(&tokens).unwrap();
    let loaded = load_tokens().unwrap().expect("tokens should load");
    assert_eq!(loaded, tokens);
}

#[test]
fn load_missing_returns_none() {
    let home = TempDir::new("auth_missing");
    let _guard = HomeGuard::new(home.path());

    assert!(load_tokens().unwrap().is_none());
}

#[test]
fn load_corrupt_returns_error() {
    let home = TempDir::new("auth_corrupt");
    let _guard = HomeGuard::new(home.path());

    let f = ms_json(&home);
    fs::create_dir_all(f.parent().unwrap()).unwrap();
    fs::write(&f, b"not json").unwrap();

    assert!(load_tokens().is_err());
}

#[test]
fn clear_removes_file() {
    let home = TempDir::new("auth_clear");
    let _guard = HomeGuard::new(home.path());

    save_tokens(&sample_tokens()).unwrap();
    assert!(ms_json(&home).exists());

    clear_tokens().unwrap();
    assert!(!ms_json(&home).exists());
}

#[test]
fn clear_missing_is_ok() {
    let home = TempDir::new("auth_clear_missing");
    let _guard = HomeGuard::new(home.path());

    clear_tokens().unwrap();
}

#[test]
fn ms_tokens_serde_omits_missing_expires() {
    let tokens: MsTokens =
        serde_json::from_str(r#"{"access_token":"a","refresh_token":"r"}"#).unwrap();
    assert_eq!(tokens.access_token, "a");
    assert_eq!(tokens.refresh_token, "r");
    assert!(tokens.expires_in.is_none());
}

#[test]
fn mc_profile_serializes_all_fields() {
    let profile = McProfile {
        username: "Steve".to_string(),
        uuid: "uuid".to_string(),
        access_token: "token".to_string(),
        xuid: "xuid".to_string(),
        has_license: true,
        expires_in: Some(86400),
    };
    let value = serde_json::to_value(&profile).unwrap();
    assert_eq!(value["username"], "Steve");
    assert_eq!(value["uuid"], "uuid");
    assert_eq!(value["access_token"], "token");
    assert_eq!(value["xuid"], "xuid");
    assert_eq!(value["has_license"], true);
    assert_eq!(value["expires_in"], 86400);
}

#[test]
fn no_license_profile_shape() {
    let profile = McProfile {
        username: "no_license".to_string(),
        uuid: "no_license".to_string(),
        access_token: "no_license".to_string(),
        xuid: "real_xuid".to_string(),
        has_license: false,
        expires_in: None,
    };
    let value = serde_json::to_value(&profile).unwrap();
    assert_eq!(value["username"], "no_license");
    assert_eq!(value["has_license"], false);
    assert_eq!(value["xuid"], "real_xuid");
    assert!(value["expires_in"].is_null());
}

#[test]
fn tokens_file_at_uses_custom_dir() {
    let home = TempDir::new("auth_at_tokens_file");
    let _guard = HomeGuard::new(home.path());

    let custom = home.join("custom_auth");
    let path = tokens_file_at(Some(&custom)).unwrap();
    assert_eq!(path, custom.join("ms.json"));
}

#[test]
fn tokens_file_at_none_uses_config() {
    let home = TempDir::new("auth_at_tokens_file_none");
    let _guard = HomeGuard::new(home.path());

    assert_eq!(
        tokens_file_at(None).unwrap(),
        home.path().join("rml").join("auth").join("ms.json")
    );
}

#[test]
fn save_load_at_custom_dir_roundtrip() {
    let home = TempDir::new("auth_at_roundtrip");
    let _guard = HomeGuard::new(home.path());

    let custom = home.join("custom_auth");
    let tokens = sample_tokens();
    save_tokens_at(Some(&custom), &tokens).unwrap();

    assert!(custom.join("ms.json").exists());
    assert!(
        !home
            .path()
            .join("rml")
            .join("auth")
            .join("ms.json")
            .exists()
    );

    let loaded = load_tokens_at(Some(&custom)).unwrap().expect("tokens");
    assert_eq!(loaded, tokens);
}

#[test]
fn save_at_custom_dir_does_not_touch_config_dir() {
    let home = TempDir::new("auth_at_isolation");
    let _guard = HomeGuard::new(home.path());

    let custom = home.join("other_auth");
    save_tokens_at(Some(&custom), &sample_tokens()).unwrap();

    assert!(
        load_tokens().unwrap().is_none(),
        "default dir must stay empty"
    );
}

#[test]
fn clear_at_custom_dir_removes_only_custom() {
    let home = TempDir::new("auth_at_clear");
    let _guard = HomeGuard::new(home.path());

    let custom = home.join("custom_auth");
    save_tokens(&sample_tokens()).unwrap();
    save_tokens_at(Some(&custom), &sample_tokens()).unwrap();

    clear_tokens_at(Some(&custom)).unwrap();

    assert!(!custom.join("ms.json").exists());
    assert!(ms_json(&home).exists(), "default ms.json must remain");
}

#[test]
fn load_at_custom_missing_returns_none() {
    let home = TempDir::new("auth_at_missing");
    let _guard = HomeGuard::new(home.path());

    let custom = home.join("nope");
    assert!(load_tokens_at(Some(&custom)).unwrap().is_none());
}
