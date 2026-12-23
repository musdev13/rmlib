use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::core::auth::{McProfile, get_profile, refresh_tokens};

use super::dto::{Profile, ProfileKind};
use super::error::ProfileError;
use super::store::{load_profile_at, save_profile_at};

// Renewed an hour early so the token does not expire during a game session
const REFRESH_MARGIN_SECS: u64 = 3600;
// A Minecraft token lives a day: used when the response has no lifetime
const DEFAULT_TOKEN_SECS: u64 = 86_400;

pub(crate) fn needs_refresh(profile: &Profile, now: u64) -> bool {
    match profile.expires_at {
        Some(expires_at) => expires_at <= now.saturating_add(REFRESH_MARGIN_SECS),
        None => true,
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub async fn refresh_ms_profile_at(
    auth_dir: Option<&Path>,
    username: &str,
) -> Result<Profile, ProfileError> {
    let mut profile = load_profile_at(auth_dir, ProfileKind::Ms, username)?
        .ok_or_else(|| ProfileError::NotFound(username.to_string()))?;

    let now = now_secs();
    if !needs_refresh(&profile, now) {
        return Ok(profile);
    }

    let refresh_token = profile
        .refresh_token
        .clone()
        .ok_or(ProfileError::NoRefreshToken)?;
    let tokens = refresh_tokens(&refresh_token).await?;
    // Microsoft may revoke the old refresh token: keep the new one even if the next step fails
    profile.refresh_token = Some(tokens.refresh_token);
    let data = match get_profile(&tokens.access_token).await {
        Ok(data) => data,
        Err(e) => {
            save_profile_at(auth_dir, ProfileKind::Ms, &profile)?;
            return Err(e.into());
        }
    };

    apply(&mut profile, data, now);
    save_profile_at(auth_dir, ProfileKind::Ms, &profile)?;
    Ok(profile)
}

// The username stays: the file is looked up by it
fn apply(profile: &mut Profile, data: McProfile, now: u64) {
    profile.xuid = Some(data.xuid);
    profile.has_license = Some(data.has_license);
    // Without a license these are placeholders
    if data.has_license {
        profile.access_token = data.access_token;
        profile.expires_at =
            Some(now.saturating_add(data.expires_in.unwrap_or(DEFAULT_TOKEN_SECS)));
        profile.uuid = Some(data.uuid);
    }
}

pub async fn refresh_ms_profile(username: &str) -> Result<Profile, ProfileError> {
    refresh_ms_profile_at(None, username).await
}

#[cfg(test)]
mod tests {
    use super::{McProfile, Profile, apply, needs_refresh};

    fn profile(expires_at: Option<u64>) -> Profile {
        Profile {
            username: "Musek".to_string(),
            uuid: None,
            access_token: "tok".to_string(),
            client_token: None,
            xuid: None,
            has_license: None,
            refresh_token: None,
            expires_at,
        }
    }

    fn answer(has_license: bool) -> McProfile {
        let value = |s: &str| if has_license { s } else { "no_license" }.to_string();
        McProfile {
            username: value("Renamed"),
            uuid: value("new-uuid"),
            access_token: value("new-token"),
            xuid: "xuid".to_string(),
            has_license,
            expires_in: has_license.then_some(100),
        }
    }

    #[test]
    fn apply_updates_everything_but_the_username() {
        let mut p = profile(Some(500));
        apply(&mut p, answer(true), 1_000);
        assert_eq!(p.username, "Musek");
        assert_eq!(p.uuid.as_deref(), Some("new-uuid"));
        assert_eq!(p.access_token, "new-token");
        assert_eq!(p.expires_at, Some(1_100));
        assert_eq!(p.has_license, Some(true));
    }

    #[test]
    fn apply_without_a_license_keeps_the_uuid_and_token() {
        let mut p = profile(Some(500));
        p.uuid = Some("old-uuid".to_string());
        apply(&mut p, answer(false), 1_000);
        assert_eq!(p.uuid.as_deref(), Some("old-uuid"));
        assert_eq!(p.access_token, "tok");
        assert_eq!(p.has_license, Some(false));
        assert!(needs_refresh(&p, 1_000));
    }

    #[test]
    fn needs_refresh_without_expiry() {
        assert!(needs_refresh(&profile(None), 1_000));
    }

    #[test]
    fn needs_refresh_expired() {
        assert!(needs_refresh(&profile(Some(500)), 1_000));
    }

    #[test]
    fn needs_refresh_within_an_hour() {
        assert!(needs_refresh(&profile(Some(1_000 + 3_600)), 1_000));
        assert!(needs_refresh(&profile(Some(1_000 + 1_800)), 1_000));
    }

    #[test]
    fn needs_refresh_fresh_profile_is_kept() {
        assert!(!needs_refresh(&profile(Some(1_000 + 3_601)), 1_000));
    }

    #[test]
    fn needs_refresh_does_not_overflow() {
        assert!(needs_refresh(&profile(Some(u64::MAX)), u64::MAX - 10));
    }
}
