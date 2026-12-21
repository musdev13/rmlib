use super::dto::*;

pub async fn login(
    login: String,
    passwd: String,
) -> Result<AuthResult, Box<dyn std::error::Error + Send + Sync>> {
    let client = musutils::http::client();

    let request_body = AuthRequest {
        username: &login,
        password: &passwd,
        client_token: crate::CLIENT_TOKEN,
        request_user: true,
    };

    let response = client
        .post("https://authserver.ely.by/auth/authenticate")
        .json(&request_body)
        .send()
        .await?
        .error_for_status()?
        .json::<AuthApiResponse>()
        .await?;

    let profile = response
        .selected_profile
        .ok_or("Selected profile not found in response")?;

    Ok(AuthResult {
        access_token: response.access_token,
        client_token: response.client_token,
        profile_id: profile.id,
        profile_name: profile.name,
    })
}
