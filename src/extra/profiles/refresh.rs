use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::core::auth::{get_profile, refresh_tokens};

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

    // The username stays: the file is looked up by it
    profile.access_token = data.access_token;
    profile.expires_at = Some(now.saturating_add(data.expires_in.unwrap_or(DEFAULT_TOKEN_SECS)));
    profile.uuid = Some(data.uuid);
    profile.xuid = Some(data.xuid);
    profile.has_license = Some(data.has_license);

    save_profile_at(auth_dir, ProfileKind::Ms, &profile)?;
    Ok(profile)
}

pub async fn refresh_ms_profile(username: &str) -> Result<Profile, ProfileError> {
    refresh_ms_profile_at(None, username).await
}

#[cfg(test)]
mod tests {
    use super::{Profile, needs_refresh};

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
