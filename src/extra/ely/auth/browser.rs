use std::{error::Error, time::Duration};

use super::dto::AuthResult;
use serde::{Deserialize, Serialize};

const DEVICE_URL: &str = "https://account.ely.by/api/oauth2/v1/devicecode";
pub(super) const TOKEN_URL: &str = "https://account.ely.by/api/oauth2/v1/token";
const PROFILE_URL: &str = "https://account.ely.by/api/mojang/services/minecraft/profile";
// `offline_access` gets a refresh token
pub(super) const SCOPE: &str = "account_info minecraft_server_session offline_access";
/// Public OAuth client registered for the rml launcher. This identifier is not a secret.
pub const ELY_CLIENT_ID: &str = "rml";

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ElyDeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    /// The same page with the code already filled in.
    #[serde(default)]
    pub verification_uri_complete: Option<String>,
    pub interval: u64,
    pub expires_in: u64,
}
#[derive(Deserialize)]
struct Token {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default, deserialize_with = "super::dto::lifetime")]
    expires_in: Option<u64>,
}
#[derive(Deserialize)]
struct Profile {
    id: String,
    name: String,
}

/// Authorize in the browser and return an Ely.by Minecraft session.
pub async fn login_with_browser<F>(on_code: F) -> Result<AuthResult, Box<dyn Error + Send + Sync>>
where
    F: FnOnce(&ElyDeviceCode),
{
    login_with_browser_with_client_id(ELY_CLIENT_ID, on_code).await
}

/// Authorize with a registered Ely.by public OAuth client and return an Ely.by Minecraft session.
pub async fn login_with_browser_with_client_id<F>(
    client_id: &str,
    on_code: F,
) -> Result<AuthResult, Box<dyn Error + Send + Sync>>
where
    F: FnOnce(&ElyDeviceCode),
{
    if client_id.trim().is_empty() {
        return Err("Ely.by OAuth client ID cannot be empty".into());
    }
    let client = musutils::http::client();
    let device: ElyDeviceCode = client
        .post(DEVICE_URL)
        .form(&[("client_id", client_id), ("scope", SCOPE)])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    on_code(&device);

    let expires = tokio::time::Instant::now() + Duration::from_secs(device.expires_in);
    let mut interval = device.interval.max(1);
    let token = loop {
        if tokio::time::Instant::now() >= expires {
            return Err("Ely.by device authorization expired".into());
        }
        tokio::time::sleep(Duration::from_secs(interval)).await;
        let response = client
            .post(TOKEN_URL)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", client_id),
                ("device_code", device.device_code.as_str()),
            ])
            .send()
            .await?;
        if response.status().is_success() {
            break response.json::<Token>().await?;
        }
        let value: serde_json::Value = response.json().await.unwrap_or_default();
        match value.get("error").and_then(|v| v.as_str()).unwrap_or("") {
            "authorization_pending" => continue,
            "slow_down" => {
                interval += 5;
                continue;
            }
            err => {
                let description = value
                    .get("error_description")
                    .and_then(|v| v.as_str())
                    .unwrap_or("no description returned");
                return Err(
                    format!("Ely.by browser authorization failed: {err}: {description}").into(),
                );
            }
        }
    };

    let profile: Profile = client
        .get(PROFILE_URL)
        .bearer_auth(&token.access_token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(AuthResult {
        access_token: token.access_token,
        client_token: crate::CLIENT_TOKEN.to_string(),
        profile_id: profile.id,
        profile_name: profile.name,
        refresh_token: token.refresh_token,
        expires_in: token.expires_in,
    })
}

#[cfg(test)]
mod tests {
    use super::login_with_browser_with_client_id;

    #[tokio::test]
    async fn empty_client_id_fails_before_request_or_callback() {
        let mut called = false;
        let error = login_with_browser_with_client_id("  ", |_| called = true)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("cannot be empty"));
        assert!(!called);
    }
}
