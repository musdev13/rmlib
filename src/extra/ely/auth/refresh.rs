//! Renewing Ely.by tokens. No error here holds a token or the text of an answer.

use reqwest::{RequestBuilder, StatusCode};
use serde::Deserialize;

use super::browser::{ELY_CLIENT_ID, SCOPE, TOKEN_URL};
use super::dto::AuthApiResponse;
use crate::core::auth::AuthError;

const AUTH_URL: &str = "https://authserver.ely.by/auth/refresh";

/// Where the requests go; tests point it at a local server.
pub(crate) struct Servers {
    pub oauth: String,
    pub auth: String,
}

impl Default for Servers {
    fn default() -> Self {
        Self {
            oauth: TOKEN_URL.to_string(),
            auth: AUTH_URL.to_string(),
        }
    }
}

pub(crate) enum RefreshError {
    /// Only a new sign-in helps.
    Refused,
    /// Worth trying again later.
    Failed(AuthError),
}

/// `None` fields keep their saved values.
pub(crate) struct ElyTokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<u64>,
    pub client_token: Option<String>,
    pub profile_id: Option<String>,
}

#[derive(Deserialize)]
struct OauthResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default, deserialize_with = "super::dto::lifetime")]
    expires_in: Option<u64>,
}

fn invalid_answer() -> RefreshError {
    RefreshError::Failed(AuthError::InvalidResponse(
        "Ely.by sent an invalid answer".into(),
    ))
}

async fn send(request: RequestBuilder) -> Result<(StatusCode, String), RefreshError> {
    let failed = |e: reqwest::Error| RefreshError::Failed(e.into());
    let response = request.send().await.map_err(failed)?;
    let status = response.status();
    Ok((status, response.text().await.map_err(failed)?))
}

fn status_error(status: StatusCode) -> RefreshError {
    RefreshError::Failed(AuthError::Status {
        code: status.as_u16(),
        body: "Ely.by could not renew the login".into(),
    })
}

pub(crate) async fn oauth(
    servers: &Servers,
    refresh_token: &str,
) -> Result<ElyTokens, RefreshError> {
    let request = musutils::http::client().post(&servers.oauth).form(&[
        ("grant_type", "refresh_token"),
        ("client_id", ELY_CLIENT_ID),
        ("refresh_token", refresh_token),
        ("scope", SCOPE),
    ]);
    let (status, text) = send(request).await?;
    if !status.is_success() {
        let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let error = value["error"].as_str().unwrap_or("");
        let lower = text.to_lowercase();
        let about_token = lower.contains("refresh token") || lower.contains("refresh_token");
        let refused = status.is_client_error()
            && status != StatusCode::TOO_MANY_REQUESTS
            && (error == "invalid_grant"
                || (error == "invalid_request" || status == StatusCode::UNAUTHORIZED)
                    && about_token);
        return Err(if refused {
            RefreshError::Refused
        } else {
            status_error(status)
        });
    }
    let answer: OauthResponse = serde_json::from_str(&text).map_err(|_| invalid_answer())?;
    Ok(ElyTokens {
        access_token: answer.access_token,
        refresh_token: answer.refresh_token,
        expires_in: answer.expires_in,
        client_token: None,
        profile_id: None,
    })
}

/// For a login with a password; the server takes expired tokens too.
pub(crate) async fn password(
    servers: &Servers,
    access_token: &str,
    client_token: &str,
) -> Result<ElyTokens, RefreshError> {
    let request = musutils::http::client()
        .post(&servers.auth)
        .json(&serde_json::json!({
            "accessToken": access_token,
            "clientToken": client_token,
            "requestUser": false,
        }));
    let (status, text) = send(request).await?;
    if !status.is_success() {
        let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let refused =
            matches!(status.as_u16(), 401 | 403) && value["error"] == "ForbiddenOperationException";
        return Err(if refused {
            RefreshError::Refused
        } else {
            status_error(status)
        });
    }
    let answer: AuthApiResponse = serde_json::from_str(&text).map_err(|_| invalid_answer())?;
    Ok(ElyTokens {
        access_token: answer.access_token,
        refresh_token: None,
        expires_in: None,
        client_token: Some(answer.client_token),
        profile_id: answer.selected_profile.map(|p| p.id),
    })
}
