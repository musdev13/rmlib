use std::{error::Error, fmt};

use super::dto::*;

#[derive(Debug)]
pub enum ElyAuthError {
    TwoFactorRequired,
    Http { status: u16, message: String },
    Request(reqwest::Error),
    InvalidResponse(String),
}

impl fmt::Display for ElyAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TwoFactorRequired => write!(f, "Ely.by account requires a two-factor code"),
            Self::Http { status, message } => write!(f, "Ely.by HTTP {status}: {message}"),
            Self::Request(e) => write!(f, "Ely.by request failed: {e}"),
            Self::InvalidResponse(e) => write!(f, "invalid Ely.by response: {e}"),
        }
    }
}
impl Error for ElyAuthError {}

pub async fn login(
    login: String,
    passwd: String,
) -> Result<AuthResult, Box<dyn Error + Send + Sync>> {
    login_with_totp(login, passwd, None).await
}

pub async fn login_with_totp(
    login: String,
    passwd: String,
    totp: Option<&str>,
) -> Result<AuthResult, Box<dyn Error + Send + Sync>> {
    let password = match totp {
        Some(code) => format!("{passwd}:{code}"),
        None => passwd,
    };
    let request_body = AuthRequest {
        username: &login,
        password: &password,
        client_token: crate::CLIENT_TOKEN,
        request_user: true,
    };
    let response = musutils::http::client()
        .post("https://authserver.ely.by/auth/authenticate")
        .json(&request_body)
        .send()
        .await
        .map_err(ElyAuthError::Request)?;
    let status = response.status();
    let text = response.text().await.map_err(ElyAuthError::Request)?;
    if !status.is_success() {
        let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let message = value
            .get("errorMessage")
            .and_then(|v| v.as_str())
            .unwrap_or(&text);
        if totp.is_none() && message == "Account protected with two factor auth." {
            return Err(Box::new(ElyAuthError::TwoFactorRequired));
        }
        return Err(Box::new(ElyAuthError::Http {
            status: status.as_u16(),
            message: message.to_string(),
        }));
    }
    let response: AuthApiResponse =
        serde_json::from_str(&text).map_err(|e| ElyAuthError::InvalidResponse(e.to_string()))?;
    let profile = response
        .selected_profile
        .ok_or_else(|| ElyAuthError::InvalidResponse("selected profile missing".into()))?;
    Ok(AuthResult {
        access_token: response.access_token,
        client_token: response.client_token,
        profile_id: profile.id,
        profile_name: profile.name,
        refresh_token: None,
        expires_in: None,
    })
}
