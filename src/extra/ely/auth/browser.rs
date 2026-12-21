use std::{error::Error, time::Duration};

use super::dto::AuthResult;
use serde::{Deserialize, Serialize};

const CLIENT_ID: &str = "ely";
const DEVICE_URL: &str = "https://account.ely.by/api/oauth2/v1/devicecode";
const TOKEN_URL: &str = "https://account.ely.by/api/oauth2/v1/token";
const PROFILE_URL: &str = "https://account.ely.by/api/mojang/services/minecraft/profile";
const SCOPE: &str = "account_info minecraft_server_session";

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ElyDeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub interval: u64,
    pub expires_in: u64,
}
#[derive(Deserialize)]
struct Token {
    access_token: String,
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
    let client = musutils::http::client();
    let device: ElyDeviceCode = client
        .post(DEVICE_URL)
        .form(&[("client_id", CLIENT_ID), ("scope", SCOPE)])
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
                ("client_id", CLIENT_ID),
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
            err => return Err(format!("Ely.by browser authorization failed: {err}").into()),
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
    })
}
