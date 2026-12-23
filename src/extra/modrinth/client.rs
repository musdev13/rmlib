use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;

use super::error::ModrinthError;

pub const API_BASE: &str = "https://api.modrinth.com/v2";

const USER_AGENT: &str = concat!(
    "musdev13/rmlib/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/musdev13/rmlib)"
);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a download may stay silent; its total duration is not limited.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
static DOWNLOAD_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

pub(crate) fn client() -> &'static reqwest::Client {
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(30))
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// Client for file downloads. API calls use [`client`].
pub(crate) fn download_client() -> &'static reqwest::Client {
    DOWNLOAD_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

pub(crate) async fn get_json<T: DeserializeOwned>(
    path: &str,
    query: &[(&str, String)],
) -> Result<T, ModrinthError> {
    let url = format!("{API_BASE}{path}");
    let mut req = client().get(&url);
    if !query.is_empty() {
        req = req.query(query);
    }
    let response = req.send().await?;
    parse_response(response).await
}

pub(crate) fn build_error(status: u16, body: &str) -> ModrinthError {
    if status == 429 {
        return ModrinthError::RateLimited { retry_after: None };
    }
    if status == 404 {
        return ModrinthError::NotFound(body.to_string());
    }
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        let code = value
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let description = value
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if !code.is_empty() || !description.is_empty() {
            return ModrinthError::Api { code, description };
        }
    }
    ModrinthError::Status {
        code: status,
        body: body.to_string(),
    }
}

pub(crate) async fn parse_response<T: DeserializeOwned>(
    response: reqwest::Response,
) -> Result<T, ModrinthError> {
    let status = response.status();
    if status.as_u16() == 429 {
        return Err(ModrinthError::RateLimited {
            retry_after: response
                .headers()
                .get("retry-after")
                .and_then(|h| h.to_str().ok()?.parse().ok()),
        });
    }
    let text = response.text().await?;
    if !status.is_success() {
        return Err(build_error(status.as_u16(), &text));
    }
    Ok(serde_json::from_str::<T>(&text)?)
}
