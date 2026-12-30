use std::path::Path;
use std::time::{Duration, Instant};

use musutils::types::Status;

use super::dto::{DeviceCode, DeviceCodeResponse, MsTokens, TokenErrorResponse, TokenResponse};
use super::error::AuthError;
use super::store::save_tokens_at;
use crate::core::terminal::sanitize;

const DEVICE_CODE_URL: &str = "https://login.live.com/oauth20_connect.srf";
const TOKEN_URL: &str = "https://login.live.com/oauth20_token.srf";
const SCOPE: &str = "XboxLive.signin offline_access";
const DEFAULT_CODE_SECS: u64 = 15 * 60;

pub async fn request_device_code() -> Result<DeviceCode, AuthError> {
    request_device_code_from(DEVICE_CODE_URL).await
}

pub(super) async fn request_device_code_from(url: &str) -> Result<DeviceCode, AuthError> {
    let response: DeviceCodeResponse = musutils::http::client()
        .post(url)
        .form(&[
            ("client_id", crate::CLIENT_ID),
            ("scope", SCOPE),
            ("response_type", "device_code"),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    Ok(DeviceCode {
        device_code: response.device_code,
        user_code: response.user_code,
        verification_uri: response.verification_uri,
        interval: response.interval.unwrap_or(5).max(1),
        expires_in: response.expires_in,
    })
}

pub async fn poll_device_code(
    dir: Option<&Path>,
    device: &DeviceCode,
) -> Result<MsTokens, AuthError> {
    poll_device_code_at(TOKEN_URL, dir, device).await
}

pub(super) async fn poll_device_code_at(
    url: &str,
    dir: Option<&Path>,
    device: &DeviceCode,
) -> Result<MsTokens, AuthError> {
    let client = musutils::http::client();
    let mut interval = device.interval.max(1);
    let started = Instant::now();
    let lifetime = Duration::from_secs(device.expires_in.unwrap_or(DEFAULT_CODE_SECS));

    loop {
        tokio::time::sleep(Duration::from_secs(interval)).await;
        // The server says so too, but it may be out of reach
        if started.elapsed() >= lifetime {
            return Err(AuthError::DeviceCodeExpired);
        }

        let response = client
            .post(url)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", crate::CLIENT_ID),
                ("device_code", &device.device_code),
            ])
            .send()
            .await;

        // Without an answer the user can still enter the code: ask again
        let Ok(response) = response else { continue };
        let status = response.status();
        if status.is_server_error() {
            continue;
        }
        let Ok(text) = response.text().await else {
            continue;
        };

        if status.is_success() {
            let tokens: TokenResponse = serde_json::from_str(&text)?;
            let tokens = MsTokens {
                access_token: tokens.access_token,
                refresh_token: tokens.refresh_token,
                expires_in: tokens.expires_in,
            };
            save_tokens_at(dir, &tokens)?;
            return Ok(tokens);
        }

        let err: TokenErrorResponse =
            serde_json::from_str(&text).map_err(|_| AuthError::Status {
                code: status.as_u16(),
                body: text.clone(),
            })?;

        match err.error.as_str() {
            "authorization_pending" => continue,
            "slow_down" => {
                interval += 5;
                continue;
            }
            "expired_token" => return Err(AuthError::DeviceCodeExpired),
            _ => {
                return Err(AuthError::DeviceCode {
                    error: err.error,
                    description: err.error_description,
                });
            }
        }
    }
}

pub async fn login_at(dir: Option<&Path>) -> Result<MsTokens, AuthError> {
    let device = request_device_code().await?;
    eprintln!(
        "{}: open {} and enter code {}",
        Status::Note.as_colored_str(),
        sanitize(&device.verification_uri),
        sanitize(&device.user_code)
    );
    poll_device_code(dir, &device).await
}

pub async fn login() -> Result<MsTokens, AuthError> {
    login_at(None).await
}
