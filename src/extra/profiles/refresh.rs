use std::fs::{File, TryLockError};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(feature = "ely")]
use base64::Engine;
#[cfg(feature = "ely")]
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use crate::core::auth::{AuthError, McProfile, get_profile, refresh_tokens};
#[cfg(feature = "ely")]
use crate::extra::ely::auth::AuthResult;
#[cfg(feature = "ely")]
use crate::extra::ely::auth::refresh::{self as ely, RefreshError, Servers};

use super::dto::{Profile, ProfileKind};
use super::error::ProfileError;
use super::store::{list_profiles_at, load_profile_at, profile_path_at, save_profile_at};

// Renewed early so the token does not expire during a game session
const MS_MARGIN_SECS: u64 = 3600;
const ELY_MARGIN_SECS: u64 = 6 * 3600;
// A Minecraft token lives a day: used when the response has no lifetime
const DEFAULT_TOKEN_SECS: u64 = 86_400;
#[cfg(feature = "ely")]
const DEFAULT_ELY_TOKEN_SECS: u64 = 2 * 86_400;
const LOCK_RETRY: Duration = Duration::from_millis(100);
const LOCK_WAIT: Duration = Duration::from_secs(60);

fn needs_refresh(profile: &Profile, kind: ProfileKind, now: u64) -> bool {
    let margin = match kind {
        ProfileKind::Ms => MS_MARGIN_SECS,
        // Without the feature there is nothing to renew it with
        ProfileKind::Ely if !cfg!(feature = "ely") => return false,
        ProfileKind::Ely => ELY_MARGIN_SECS,
    };
    match profile.expires_at {
        Some(expires_at) => expires_at <= now.saturating_add(margin),
        None => true,
    }
}

/// Whether the token of the profile is expired or about to be.
pub fn profile_needs_refresh(profile: &Profile, kind: ProfileKind) -> bool {
    needs_refresh(profile, kind, now_secs())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The claims of a JWT. The signature is not checked.
#[cfg(feature = "ely")]
fn jwt_claims(token: &str) -> Option<serde_json::Value> {
    let payload = token.split('.').nth(1)?.trim_end_matches('=');
    let bytes = URL_SAFE_NO_PAD.decode(payload).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[cfg(feature = "ely")]
fn jwt_expiry(token: &str) -> Option<u64> {
    jwt_claims(token)?.get("exp")?.as_u64()
}

/// Until when a token that was refused a renewal still works.
#[cfg(feature = "ely")]
fn still_works_until(old: &Profile, now: u64) -> Option<u64> {
    let claims = jwt_claims(&old.access_token)?;
    match claims.get("exp") {
        Some(exp) => exp.as_u64().filter(|&exp| exp > now + 60),
        // Older browser logins have a token that never expires and nothing to renew it with.
        // With a refresh token the refusal means that the access was revoked.
        None => old
            .refresh_token
            .is_none()
            .then_some(now + DEFAULT_ELY_TOKEN_SECS),
    }
}

/// A token without an end is still renewed now and then: this shows whether it was revoked.
#[cfg(feature = "ely")]
fn ely_expires_at(token: &str, expires_in: Option<u64>, now: u64) -> u64 {
    expires_in
        .map(|secs| now.saturating_add(secs))
        .or_else(|| jwt_expiry(token))
        .unwrap_or_else(|| now.saturating_add(DEFAULT_ELY_TOKEN_SECS))
}

#[cfg(feature = "ely")]
impl Profile {
    /// The profile to save after an Ely.by login.
    pub fn from_ely(login: AuthResult) -> Profile {
        let expires_at = ely_expires_at(&login.access_token, login.expires_in, now_secs());
        Profile {
            username: login.profile_name,
            uuid: Some(login.profile_id),
            access_token: login.access_token,
            client_token: Some(login.client_token),
            xuid: None,
            has_license: None,
            refresh_token: login.refresh_token,
            expires_at: Some(expires_at),
        }
    }
}

/// Held while one process renews a profile; released when dropped.
///
/// Goes on without the lock where the disk has none, or after [`LOCK_WAIT`].
async fn lock(path: &Path) -> Option<File> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("refresh.lock"))
        .ok()?;
    let deadline = tokio::time::Instant::now() + LOCK_WAIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(TryLockError::WouldBlock) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(LOCK_RETRY).await;
            }
            Err(_) => return None,
        }
    }
}

fn load(
    auth_dir: Option<&Path>,
    kind: ProfileKind,
    username: &str,
) -> Result<Profile, ProfileError> {
    load_profile_at(auth_dir, kind, username)?
        .ok_or_else(|| ProfileError::NotFound(username.to_string()))
}

/// The saved profile if it is no longer `old`: signed in again or renewed elsewhere.
/// Fails if it was deleted, so that it is not created again.
fn changed(
    auth_dir: Option<&Path>,
    kind: ProfileKind,
    old: &Profile,
) -> Result<Option<Profile>, ProfileError> {
    let current = load(auth_dir, kind, &old.username)?;
    Ok((current != *old).then_some(current))
}

/// Renew the token of a saved profile if it is about to expire.
///
/// An Ely.by profile is returned as saved without the `ely` feature.
pub async fn refresh_profile_at(
    auth_dir: Option<&Path>,
    kind: ProfileKind,
    username: &str,
) -> Result<Profile, ProfileError> {
    refresh_with(
        auth_dir,
        kind,
        username,
        #[cfg(feature = "ely")]
        &Servers::default(),
    )
    .await
}

async fn refresh_with(
    auth_dir: Option<&Path>,
    kind: ProfileKind,
    username: &str,
    #[cfg(feature = "ely")] servers: &Servers,
) -> Result<Profile, ProfileError> {
    let profile = load(auth_dir, kind, username)?;
    if !needs_refresh(&profile, kind, now_secs()) {
        return Ok(profile);
    }
    let _lock = lock(&profile_path_at(auth_dir, kind, username)?).await;
    // Whoever held the lock may have renewed it
    let profile = load(auth_dir, kind, username)?;
    let now = now_secs();
    if !needs_refresh(&profile, kind, now) {
        return Ok(profile);
    }
    match kind {
        ProfileKind::Ms => renew_ms(auth_dir, profile, now).await,
        #[cfg(feature = "ely")]
        ProfileKind::Ely => renew_ely(auth_dir, profile, now, servers).await,
        #[cfg(not(feature = "ely"))]
        ProfileKind::Ely => Ok(profile),
    }
}

fn invalid_grant(error: &AuthError) -> bool {
    let AuthError::Status { body, .. } = error else {
        return false;
    };
    serde_json::from_str::<serde_json::Value>(body).is_ok_and(|v| v["error"] == "invalid_grant")
}

async fn renew_ms(
    auth_dir: Option<&Path>,
    old: Profile,
    now: u64,
) -> Result<Profile, ProfileError> {
    let kind = ProfileKind::Ms;
    let refresh_token = old
        .refresh_token
        .as_deref()
        .ok_or(ProfileError::NoRefreshToken)?;
    let tokens = match refresh_tokens(refresh_token).await {
        Ok(tokens) => tokens,
        Err(e) if invalid_grant(&e) => {
            return changed(auth_dir, kind, &old)?
                .ok_or_else(|| ProfileError::SignInAgain(old.username.clone()));
        }
        Err(e) => return Err(e.into()),
    };
    let mut profile = old.clone();
    // Microsoft may revoke the old refresh token: keep the new one even if the next step fails
    profile.refresh_token = Some(tokens.refresh_token);
    let data = get_profile(&tokens.access_token).await;
    if let Some(current) = changed(auth_dir, kind, &old)? {
        return Ok(current);
    }
    let data = match data {
        Ok(data) => data,
        Err(e) => {
            save_profile_at(auth_dir, kind, &profile)?;
            return Err(e.into());
        }
    };
    apply(&mut profile, data, now);
    save_profile_at(auth_dir, kind, &profile)?;
    Ok(profile)
}

#[cfg(feature = "ely")]
async fn renew_ely(
    auth_dir: Option<&Path>,
    old: Profile,
    now: u64,
    servers: &Servers,
) -> Result<Profile, ProfileError> {
    let answer = match (&old.refresh_token, &old.client_token) {
        (Some(refresh_token), _) => ely::oauth(servers, refresh_token).await,
        (None, Some(client_token)) => ely::password(servers, &old.access_token, client_token).await,
        (None, None) => return Err(ProfileError::NoRefreshToken),
    };
    let mut profile = old.clone();
    match answer {
        Ok(tokens) => {
            profile.expires_at = Some(ely_expires_at(&tokens.access_token, tokens.expires_in, now));
            profile.access_token = tokens.access_token;
            profile.refresh_token = tokens.refresh_token.or(profile.refresh_token);
            profile.client_token = tokens.client_token.or(profile.client_token);
            profile.uuid = tokens.profile_id.or(profile.uuid);
        }
        Err(RefreshError::Failed(e)) => return Err(e.into()),
        Err(RefreshError::Refused) => {
            // The saved token still works for a while
            profile.expires_at = still_works_until(&old, now);
        }
    }
    if let Some(current) = changed(auth_dir, ProfileKind::Ely, &old)? {
        return Ok(current);
    }
    if profile.expires_at.is_none() {
        return Err(ProfileError::SignInAgain(old.username));
    }
    save_profile_at(auth_dir, ProfileKind::Ely, &profile)?;
    Ok(profile)
}

/// Renew every saved profile that is about to expire, one at a time.
/// Returns only those it tried to renew.
pub async fn refresh_all_profiles_at(
    auth_dir: Option<&Path>,
) -> Vec<(ProfileKind, String, Result<Profile, ProfileError>)> {
    let mut results = Vec::new();
    for kind in [ProfileKind::Ely, ProfileKind::Ms] {
        for username in list_profiles_at(auth_dir, kind).unwrap_or_default() {
            let due = load(auth_dir, kind, &username)
                .is_ok_and(|profile| profile_needs_refresh(&profile, kind));
            if due {
                let result = refresh_profile_at(auth_dir, kind, &username).await;
                results.push((kind, username, result));
            }
        }
    }
    results
}

/// [`refresh_profile_at`] for a Microsoft profile.
pub async fn refresh_ms_profile_at(
    auth_dir: Option<&Path>,
    username: &str,
) -> Result<Profile, ProfileError> {
    refresh_profile_at(auth_dir, ProfileKind::Ms, username).await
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
    use super::{McProfile, Profile, ProfileKind, apply, needs_refresh};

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
        assert!(needs_refresh(&p, ProfileKind::Ms, 1_000));
    }

    #[test]
    fn needs_refresh_without_expiry() {
        assert!(needs_refresh(&profile(None), ProfileKind::Ms, 1_000));
    }

    #[test]
    fn needs_refresh_expired() {
        assert!(needs_refresh(&profile(Some(500)), ProfileKind::Ms, 1_000));
    }

    #[test]
    fn needs_refresh_within_an_hour() {
        assert!(needs_refresh(
            &profile(Some(1_000 + 3_600)),
            ProfileKind::Ms,
            1_000
        ));
        assert!(needs_refresh(
            &profile(Some(1_000 + 1_800)),
            ProfileKind::Ms,
            1_000
        ));
    }

    #[test]
    fn needs_refresh_fresh_profile_is_kept() {
        assert!(!needs_refresh(
            &profile(Some(1_000 + 3_601)),
            ProfileKind::Ms,
            1_000
        ));
    }

    #[test]
    fn needs_refresh_does_not_overflow() {
        assert!(needs_refresh(
            &profile(Some(u64::MAX)),
            ProfileKind::Ms,
            u64::MAX - 10
        ));
    }
}

#[cfg(all(test, feature = "ely"))]
mod ely_tests;
