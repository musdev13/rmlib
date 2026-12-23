use std::sync::OnceLock;
use std::time::Duration;

use reqwest::{Method, RequestBuilder, Response, header};
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::error::ElySkinsError;
use super::session::ElySession;

const BASE_URL: &str = "https://ely.by";

static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

fn http() -> &'static reqwest::Client {
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(concat!("rmlib/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// Client for the Ely.by skin catalogue.
///
/// The session cookie is sent only by operations that need the account, and only to Ely.by:
/// the HTTP client drops it when a redirect leads to another origin.
#[derive(Debug, Clone)]
pub struct ElySkins {
    base_url: String,
    session: Option<ElySession>,
}

impl ElySkins {
    /// Client without an account: catalogue reading only.
    pub fn anonymous() -> Self {
        Self::build(None)
    }

    pub fn new(session: ElySession) -> Self {
        Self::build(Some(session))
    }

    fn build(session: Option<ElySession>) -> Self {
        Self {
            base_url: BASE_URL.to_string(),
            session,
        }
    }

    /// Replace the site address. The session is sent there, so this is only for tests.
    #[doc(hidden)]
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_string();
        self
    }

    pub(super) fn request(
        &self,
        method: Method,
        path: &str,
        auth: bool,
    ) -> Result<RequestBuilder, ElySkinsError> {
        let mut request = http()
            .request(method, format!("{}{path}", self.base_url))
            .header(header::ACCEPT_LANGUAGE, "en");
        // On ordinary pages this header changes the response to `{"content": html}`.
        if path.starts_with("/api/") {
            request = request.header("X-Requested-With", "XMLHttpRequest");
        }
        if auth {
            let session = self.session.as_ref().ok_or_else(|| {
                ElySkinsError::NotAuthenticated("this operation needs an account".into())
            })?;
            request = request.header(header::COOKIE, session.cookie_header()?);
        }
        Ok(request)
    }

    /// Embedded page data: `alight.service.<name> = {...}`. Also returns the final path.
    pub(super) async fn page_data<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
        name: &str,
        auth: bool,
    ) -> Result<(String, T), ElySkinsError> {
        let request = self.request(Method::GET, path, auth)?.query(query);
        let response = send(request, path).await?;
        let final_path = response.url().path().to_string();
        let html = response.text().await?;
        Ok((final_path, extract_service(&html, name)?))
    }
}

pub(super) async fn send(request: RequestBuilder, what: &str) -> Result<Response, ElySkinsError> {
    let response = request.send().await?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    if status.as_u16() == 404 {
        return Err(ElySkinsError::NotFound(what.to_string()));
    }
    let body = response.text().await.unwrap_or_default();
    let body = match serde_json::from_str::<Value>(&body) {
        Ok(Value::Object(o)) if o.get("text").is_some_and(Value::is_string) => {
            strip_tags(o["text"].as_str().unwrap_or_default())
        }
        _ => body.chars().take(300).collect(),
    };
    Err(ElySkinsError::Status {
        code: status.as_u16(),
        body,
    })
}

pub(super) async fn send_json<T: DeserializeOwned>(
    request: RequestBuilder,
    what: &str,
) -> Result<T, ElySkinsError> {
    let text = send(request, what).await?.text().await?;
    parse_api(&text)
}

/// Decode an API response, turning errors reported with HTTP 200 into [`ElySkinsError::Api`].
fn parse_api<T: DeserializeOwned>(text: &str) -> Result<T, ElySkinsError> {
    let value: Value = serde_json::from_str(text).map_err(|_| {
        let start: String = text.chars().take(200).collect();
        ElySkinsError::InvalidResponse(format!("expected JSON, got: {start}"))
    })?;
    // `text` follows the account language, so only the code in `error` is reliable.
    if let Some(code) = value.get("error").and_then(Value::as_str)
        && !code.is_empty()
        && !code.contains("success")
    {
        let message = value.get("text").and_then(Value::as_str).unwrap_or("");
        let message = strip_tags(message);
        return Err(ElySkinsError::Api(if message.is_empty() {
            code.to_string()
        } else {
            message
        }));
    }
    serde_json::from_value(value).map_err(|e| ElySkinsError::InvalidResponse(e.to_string()))
}

fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_service<T: DeserializeOwned>(html: &str, name: &str) -> Result<T, ElySkinsError> {
    let marker = format!("alight.service.{name}");
    for (index, _) in html.match_indices(&marker) {
        // Skips longer names, e.g. `skins` while looking for `skin`.
        let Some(json) = html[index + marker.len()..].trim_start().strip_prefix('=') else {
            continue;
        };
        return serde_json::Deserializer::from_str(json)
            .into_iter::<T>()
            .next()
            .ok_or_else(|| ElySkinsError::InvalidResponse(format!("empty page data: {name}")))?
            .map_err(|e| ElySkinsError::InvalidResponse(format!("page data {name}: {e}")));
    }
    Err(ElySkinsError::InvalidResponse(format!(
        "page data not found: {name}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_data_ignores_longer_names_and_trailing_script() {
        let html = r#"<script>alight.service.skins = {"id":1};
            alight.service.skin = {"id":2,"name":"a;}</b>"};
            alight.service.other = 1;</script>"#;
        let value: Value = extract_service(html, "skin").unwrap();
        assert_eq!(value["id"], 2);
        assert!(extract_service::<Value>(html, "currentUser").is_err());
    }

    #[test]
    fn http_200_errors_are_detected_by_code() {
        let error = parse_api::<Value>(r#"{"text":"<p>Bad <b>size</b></p>","error":"error"}"#);
        assert!(matches!(error, Err(ElySkinsError::Api(m)) if m == "Bad size"));
        assert!(parse_api::<Value>(r#"{"text":"","error":"success_skin_edit"}"#).is_ok());
        assert!(parse_api::<Value>("<html>").is_err());
        assert!(parse_api::<Vec<String>>(r#"["a"]"#).is_ok());
    }
}
