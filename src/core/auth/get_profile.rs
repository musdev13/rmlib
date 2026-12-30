use reqwest::Response;
use serde_json::json;

use super::dto::{
    McLoginResponse, McProfile, McProfileResponse, XblResponse, XboxErrorResponse, XstsResponse,
};
use super::error::AuthError;

pub(super) struct Urls<'a> {
    pub xbl: &'a str,
    pub xsts: &'a str,
    pub mc_login: &'a str,
    pub mc_profile: &'a str,
}

const URLS: Urls<'static> = Urls {
    xbl: "https://user.auth.xboxlive.com/user/authenticate",
    xsts: "https://xsts.auth.xboxlive.com/xsts/authorize",
    mc_login: "https://api.minecraftservices.com/authentication/login_with_xbox",
    mc_profile: "https://api.minecraftservices.com/minecraft/profile",
};

async fn checked(response: Response) -> Result<Response, AuthError> {
    let Some(error) = response.error_for_status_ref().err() else {
        return Ok(response);
    };
    match response.json::<XboxErrorResponse>().await {
        Ok(answer) if answer.code != 0 => Err(AuthError::Xbox(answer.code)),
        _ => Err(error.into()),
    }
}

pub async fn get_profile(ms_access_token: &str) -> Result<McProfile, AuthError> {
    get_profile_from(&URLS, ms_access_token).await
}

pub(super) async fn get_profile_from(
    urls: &Urls<'_>,
    ms_access_token: &str,
) -> Result<McProfile, AuthError> {
    let client = musutils::http::client();

    let response = client
        .post(urls.xbl)
        .json(&json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={ms_access_token}")
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        }))
        .send()
        .await?;
    let xbl: XblResponse = checked(response).await?.json().await?;

    let xuid = xbl
        .display_claims
        .xui
        .first()
        .map(|x| x.uhs.clone())
        .ok_or_else(|| AuthError::InvalidResponse("xbl: empty DisplayClaims.xui".to_string()))?;

    let response = client
        .post(urls.xsts)
        .json(&json!({
            "Properties": {
                "SandboxId": "RETAIL",
                "UserTokens": [xbl.token]
            },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        }))
        .send()
        .await?;
    let xsts: XstsResponse = checked(response).await?.json().await?;

    let mc_response = client
        .post(urls.mc_login)
        .json(&json!({
            "identityToken": format!("XBL3.0 x={xuid};{}", xsts.token)
        }))
        .send()
        .await?;

    if mc_response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(McProfile {
            username: "no_license".into(),
            uuid: "no_license".into(),
            access_token: "no_license".into(),
            xuid,
            has_license: false,
            expires_in: None,
        });
    }
    let mc_login: McLoginResponse = mc_response.error_for_status()?.json().await?;

    let profile_response = client
        .get(urls.mc_profile)
        .bearer_auth(&mc_login.access_token)
        .send()
        .await?;

    if profile_response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(McProfile {
            username: "no_license".to_string(),
            uuid: "no_license".to_string(),
            access_token: mc_login.access_token,
            xuid,
            has_license: false,
            expires_in: mc_login.expires_in,
        });
    }

    let profile: McProfileResponse = profile_response.error_for_status()?.json().await?;

    Ok(McProfile {
        username: profile.name,
        uuid: profile.id,
        access_token: mc_login.access_token,
        xuid,
        has_license: true,
        expires_in: mc_login.expires_in,
    })
}
