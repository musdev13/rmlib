use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;

use super::error::ModrinthError;
#[cfg(test)]
pub(crate) use crate::core::download::download_client;

pub const API_BASE: &str = "https://api.modrinth.com/v2";

const USER_AGENT: &str = concat!(
    "musdev13/rmlib/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/musdev13/rmlib)"
);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Another server to send API requests to, for tests and proxies.
const API_BASE_VARIABLE: &str = "RML_MODRINTH_API";

pub(crate) fn api_base() -> String {
    std::env::var(API_BASE_VARIABLE)
        .ok()
        .filter(|base| !base.is_empty())
        .map(|base| base.trim_end_matches('/').to_string())
        .unwrap_or_else(|| API_BASE.to_string())
}

static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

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

pub(crate) async fn get_json<T: DeserializeOwned>(
    path: &str,
    query: &[(&str, String)],
) -> Result<T, ModrinthError> {
    let url = format!("{}{path}", api_base());
    let mut req = client().get(&url);
    if !query.is_empty() {
        req = req.query(query);
    }
    let response = req.send().await?;
    parse_response(response).await.map_err(|e| match e {
        // The answer does not say what was not found
        ModrinthError::NotFound(what) if what.trim().is_empty() => {
            ModrinthError::NotFound(path.trim_start_matches('/').to_string())
        }
        e => e,
    })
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
