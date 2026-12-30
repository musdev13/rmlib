use serde::{Deserialize, Deserializer, Serialize};

/// Ely.by may give a negative lifetime to a token that does not expire.
pub(super) fn lifetime<'de, D: Deserializer<'de>>(value: D) -> Result<Option<u64>, D::Error> {
    let secs = Option::<i64>::deserialize(value)?;
    Ok(secs
        .and_then(|secs| u64::try_from(secs).ok())
        .filter(|&secs| secs > 0))
}

#[derive(Serialize)]
pub struct AuthRequest<'a> {
    pub username: &'a str,
    pub password: &'a str,
    #[serde(rename = "clientToken")]
    pub client_token: &'a str,
    #[serde(rename = "requestUser")]
    pub request_user: bool,
}

#[derive(Deserialize, Debug)]
pub struct ProfileResponse {
    pub id: String,
    pub name: String,
}

#[derive(Deserialize, Debug)]
pub struct AuthApiResponse {
    #[serde(rename = "accessToken")]
    pub access_token: String,
    #[serde(rename = "clientToken")]
    pub client_token: String,
    #[serde(rename = "selectedProfile")]
    pub selected_profile: Option<ProfileResponse>,
}

#[derive(Debug, Serialize)]
pub struct AuthResult {
    pub access_token: String,
    pub client_token: String,
    pub profile_id: String,
    pub profile_name: String,
    /// Only a browser login has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// Seconds the access token lives, if Ely.by said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<u64>,
}
