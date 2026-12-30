use std::fmt;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use reqwest::Url;
use reqwest::header::HeaderValue;
use serde::de::DeserializeOwned;
use tempfile::TempPath;

use super::error::CurseForgeError;
use crate::core::download::{self, Hashes, Policy, Secret};

pub const API_BASE: &str = "https://api.curseforge.com";
/// For launchers: the library does not read it, and games and servers do not get it.
pub const KEY_VARIABLE: &str = "CURSEFORGE_API_KEY";
/// The game Minecraft.
pub(super) const GAME: u32 = 432;

const KEY_HEADER: &str = "x-api-key";
/// Files are also on other servers, which do not ask for the key.
const KEY_HOSTS: [&str; 2] = ["api.curseforge.com", "edge.forgecdn.net"];
/// Another server to send API requests to, for tests: only one on this computer.
const API_BASE_VARIABLE: &str = "RML_CURSEFORGE_API";

const USER_AGENT: &str = concat!(
    "musdev13/rmlib/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/musdev13/rmlib)"
);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const LONGEST_MESSAGE: usize = 200;

fn local_api() -> Option<Url> {
    on_this_computer(&std::env::var(API_BASE_VARIABLE).ok()?)
}

fn on_this_computer(url: &str) -> Option<Url> {
    let url = Url::parse(url).ok()?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
    (local && url.scheme() == "http").then_some(url)
}

fn takes_key(url: &Url) -> bool {
    if let Some(local) = local_api() {
        return url.origin() == local.origin();
    }
    url.scheme() == "https"
        && url.port().is_none()
        && url.host_str().is_some_and(|host| KEY_HOSTS.contains(&host))
}

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(USER_AGENT)
            // No total limit: the answer about a big modpack takes megabytes
            .read_timeout(READ_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            // A redirect would take the key along
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// Access to CurseForge with an API key, which neither `Debug` nor an error shows.
#[derive(Clone)]
pub struct CurseForge {
    key: HeaderValue,
}

impl fmt::Debug for CurseForge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CurseForge { key: hidden }")
    }
}

impl CurseForge {
    pub fn new(key: &str) -> Result<Self, CurseForgeError> {
        let key = key.trim();
        let mut value = HeaderValue::from_str(key).map_err(|_| CurseForgeError::InvalidKey)?;
        if key.is_empty() || key.contains(char::is_whitespace) || !key.is_ascii() {
            return Err(CurseForgeError::InvalidKey);
        }
        value.set_sensitive(true);
        Ok(Self { key: value })
    }

    pub(super) async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, CurseForgeError> {
        self.send(client().get(address(path)).query(query)).await
    }

    pub(super) async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<T, CurseForgeError> {
        self.send(client().post(address(path)).json(body)).await
    }

    async fn send<T: DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<T, CurseForgeError> {
        let request = request.header(KEY_HEADER, self.key.clone());
        let response = request.send().await?;
        let status = response.status();
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|h| h.to_str().ok()?.trim().parse().ok());
        let path = response.url().path().to_string();
        let text = response.text().await?;
        if status.is_success() {
            return Ok(serde_json::from_str(&text)?);
        }
        Err(match status.as_u16() {
            401 | 403 => CurseForgeError::Refused,
            404 => CurseForgeError::NotFound(path),
            429 => CurseForgeError::RateLimited { retry_after },
            code => CurseForgeError::Status {
                code,
                body: self.message(&text),
            },
        })
    }

    /// Without the key, if the server repeats it.
    fn message(&self, text: &str) -> String {
        let key = self.key.to_str().unwrap_or_default();
        text.replace(key, "***")
            .chars()
            .take(LONGEST_MESSAGE)
            .collect()
    }

    pub(crate) fn policy(&self) -> Policy {
        Policy {
            secret: Some(Secret {
                header: KEY_HEADER,
                value: self.key.clone(),
                is_for: takes_key,
            }),
            ..Policy::default()
        }
    }

    pub(crate) async fn fetch(
        &self,
        url: &str,
        dir: &Path,
        sha1: &str,
    ) -> Result<(TempPath, u64), CurseForgeError> {
        let hashes = Hashes {
            sha1: Some(sha1.to_string()),
            ..Default::default()
        };
        let urls = [url.to_string()];
        Ok(download::fetch(&self.policy(), &urls, dir, false, &hashes).await?)
    }

    /// Downloads `url` to `path` and verifies its SHA-1. Transient failures are retried.
    /// `path` is replaced only by a complete, verified file.
    pub async fn download(
        &self,
        url: &str,
        path: &Path,
        sha1: &str,
    ) -> Result<u64, CurseForgeError> {
        let dir = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        std::fs::create_dir_all(dir)?;
        let (temp, bytes) = self.fetch(url, dir, sha1).await?;
        temp.persist(path).map_err(|e| e.error)?;
        Ok(bytes)
    }
}

fn address(path: &str) -> String {
    let local = local_api();
    let base = local.as_ref().map_or(API_BASE, |url| url.as_str());
    format!("{}{path}", base.trim_end_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_for_the_named_servers_only() {
        for (url, takes) in [
            ("https://api.curseforge.com/v1/mods/1", true),
            ("https://edge.forgecdn.net/files/1/2/a.jar", true),
            ("https://EDGE.forgecdn.net/files/1/2/a.jar", true),
            ("https://edge.forgecdn.net:443/a.jar", true),
            ("http://edge.forgecdn.net/files/1/2/a.jar", false),
            ("https://edge.forgecdn.net:8443/a.jar", false),
            ("https://mediafilez.forgecdn.net/files/1/2/a.jar", false),
            ("https://edge.forgecdn.net.example.com/a.jar", false),
            ("https://edge.forgecdn.net@example.com/a.jar", false),
            ("https://sub.edge.forgecdn.net/a.jar", false),
            ("https://notcurseforge.com/", false),
            ("http://127.0.0.1:80/", false),
        ] {
            assert_eq!(takes_key(&Url::parse(url).unwrap()), takes, "{url}");
        }
    }

    #[test]
    fn only_a_server_of_this_computer_can_stand_in() {
        for (url, local) in [
            ("http://127.0.0.1:8080", true),
            ("http://[::1]:8080/", true),
            ("http://127.0.0.1.example.com:80", false),
            ("http://127.0.0.1@example.com", false),
            ("http://localhost:80", false),
            ("https://example.com", false),
            ("", false),
        ] {
            assert_eq!(on_this_computer(url).is_some(), local, "{url}");
        }
    }

    #[test]
    fn the_key_is_never_shown() {
        let client = CurseForge::new(" $2a$10$secret \n").unwrap();
        assert!(!format!("{client:?}").contains("secret"));
        assert_eq!(client.message("no key $2a$10$secret"), "no key ***");
        assert_eq!(client.message(&"я".repeat(300)).chars().count(), 200);
        for bad in ["", "  ", "a b", "a\nb", "ключ"] {
            let error = CurseForge::new(bad).unwrap_err();
            assert!(matches!(error, CurseForgeError::InvalidKey), "{bad:?}");
        }
    }
}
