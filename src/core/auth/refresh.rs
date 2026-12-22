use std::path::Path;

use super::dto::{MsTokens, TokenResponse};
use super::error::AuthError;
use super::store::save_tokens_at;

const TOKEN_URL: &str = "https://login.live.com/oauth20_token.srf";

pub async fn refresh_tokens(refresh_token: &str) -> Result<MsTokens, AuthError> {
    let client = musutils::http::client();

    let response = client
        .post(TOKEN_URL)
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", crate::CLIENT_ID),
            ("refresh_token", refresh_token),
            ("scope", "XboxLive.signin offline_access"),
        ])
        .send()
        .await?;

    let status = response.status();
    let text = response.text().await?;

    if !status.is_success() {
        return Err(AuthError::Status {
            code: status.as_u16(),
            body: text,
        });
    }

    let tokens: TokenResponse = serde_json::from_str(&text)?;
    Ok(MsTokens {
        access_token: tokens.access_token,
        refresh_token: tokens.refresh_token,
        expires_in: tokens.expires_in,
    })
}

pub async fn refresh_at(dir: Option<&Path>, refresh_token: &str) -> Result<MsTokens, AuthError> {
    let tokens = refresh_tokens(refresh_token).await?;
    save_tokens_at(dir, &tokens)?;
    Ok(tokens)
}

pub async fn refresh(refresh_token: &str) -> Result<MsTokens, AuthError> {
    refresh_at(None, refresh_token).await
}
