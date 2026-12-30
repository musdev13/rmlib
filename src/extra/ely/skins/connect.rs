//! Signing in to the skin site with the session of a browser.

use std::path::Path;
use std::time::Duration;

use tokio::time::Instant;

use super::browser::{Browser, import_session};
use super::client::ElySkins;
use super::dto::ElyAccount;
use super::error::ElySkinsError;
use super::session::{ElySession, add_site_at, link_site_at, remember_site_id_at};
use crate::extra::profiles::{ProfileKind, list_profiles_at};

/// The site signs in through account.ely.by, so a player signed in there gets the
/// `identity` cookie of the site by opening this page.
pub const SITE_LOGIN_URL: &str = "https://ely.by/authorization/login";

const FIREFOX: [Browser; 2] = [Browser::Firefox, Browser::Floorp];
const CHROME: [Browser; 2] = [Browser::Chrome, Browser::Chromium];

struct Timing {
    poll: Duration,
    timeout: Duration,
    chrome_after: Duration,
}

const TIMING: Timing = Timing {
    poll: Duration::from_secs(2),
    timeout: Duration::from_secs(60),
    chrome_after: Duration::from_secs(15),
};

/// Save the site account of the Ely.by profile `profile_name` and link the two.
///
/// Reads the session from a browser; if there is none, `open` must show the page
/// it is given in the browser. A session of another account is not saved.
pub async fn connect_site_at(
    auth_dir: Option<&Path>,
    profile_name: &str,
    open: impl FnOnce(&str),
) -> Result<ElyAccount, ElySkinsError> {
    let whoami = async |session| ElySkins::new(session).whoami().await;
    connect(auth_dir, profile_name, open, read_browser, whoami, TIMING).await
}

/// Reading cookie files blocks, so it is done aside.
async fn read_browser(browser: Browser) -> Option<ElySession> {
    let runtime = tokio::runtime::Handle::current();
    let read = move || runtime.block_on(import_session(browser, None));
    let found = tokio::task::spawn_blocking(read).await.ok()?;
    found.ok().map(|imported| imported.session)
}

async fn connect(
    auth_dir: Option<&Path>,
    profile_name: &str,
    open: impl FnOnce(&str),
    read: impl AsyncFn(Browser) -> Option<ElySession>,
    whoami: impl AsyncFn(ElySession) -> Result<ElyAccount, ElySkinsError>,
    timing: Timing,
) -> Result<ElyAccount, ElySkinsError> {
    let saved = list_profiles_at(auth_dir, ProfileKind::Ely)
        .map_err(|e| ElySkinsError::InvalidArgument(e.to_string()))?;
    if !saved.iter().any(|p| p == profile_name) {
        return Err(ElySkinsError::InvalidArgument(format!(
            "{profile_name:?} is not a saved Ely.by account"
        )));
    }
    let (session, account) = find(profile_name, open, read, whoami, timing).await?;
    add_site_at(auth_dir, &account.nickname, &session)?;
    remember_site_id_at(auth_dir, &account.nickname, account.id)?;
    link_site_at(auth_dir, profile_name, Some(&account.nickname))?;
    Ok(account)
}

async fn find(
    name: &str,
    open: impl FnOnce(&str),
    read: impl AsyncFn(Browser) -> Option<ElySession>,
    whoami: impl AsyncFn(ElySession) -> Result<ElyAccount, ElySkinsError>,
    timing: Timing,
) -> Result<(ElySession, ElyAccount), ElySkinsError> {
    let mut seen = Vec::new();
    let mut other = None;
    let mut failure = None;
    let mut check = async |session: ElySession| {
        if seen.contains(&session) {
            return None;
        }
        seen.push(session.clone());
        match whoami(session.clone()).await {
            Ok(account) if account.nickname.to_lowercase() == name.to_lowercase() => {
                return Some((session, account));
            }
            Ok(account) => other = Some(account.nickname),
            // An old cookie
            Err(ElySkinsError::NotAuthenticated(_)) => {}
            Err(e) => failure = Some(e),
        }
        None
    };

    for browser in FIREFOX {
        if let Some(session) = read(browser).await
            && let Some(found) = check(session).await
        {
            return Ok(found);
        }
    }
    open(SITE_LOGIN_URL);
    let start = Instant::now();
    let mut chrome_read = false;
    while start.elapsed() < timing.timeout {
        tokio::time::sleep(timing.poll).await;
        for browser in FIREFOX {
            if let Some(session) = read(browser).await
                && let Some(found) = check(session).await
            {
                return Ok(found);
            }
        }
        // Once: it may ask for the password of the keyring
        if !chrome_read && start.elapsed() >= timing.chrome_after {
            chrome_read = true;
            for browser in CHROME {
                if let Some(session) = read(browser).await {
                    if let Some(found) = check(session).await {
                        return Ok(found);
                    }
                    break;
                }
            }
        }
    }
    Err(failure.unwrap_or_else(|| {
        let why = match other {
            Some(other) => format!("the browser is signed in as {other}"),
            None => "no session of the site was found in the browser".into(),
        };
        ElySkinsError::NotAuthenticated(format!(
            "{why}; sign in to https://ely.by as {name} and try again"
        ))
    }))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::extra::ely::skins::site_accounts_at;
    use crate::extra::profiles::{Profile, save_profile_at};

    const FAST: Timing = Timing {
        poll: Duration::from_millis(5),
        timeout: Duration::from_millis(60),
        chrome_after: Duration::from_millis(15),
    };

    #[tokio::test]
    async fn only_the_session_of_the_profile_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let auth = Some(dir.path());
        let profile: Profile =
            serde_json::from_str(r#"{"username":"Musek","access_token":"t"}"#).unwrap();
        save_profile_at(auth, ProfileKind::Ely, &profile).unwrap();

        for (nickname, ok) in [("Stranger", false), ("musek", true)] {
            let (opened, chrome, asked) = (Cell::new(0), Cell::new(0), Cell::new(0));
            let result = connect(
                auth,
                "Musek",
                |url| {
                    assert_eq!(url, SITE_LOGIN_URL);
                    opened.set(opened.get() + 1);
                },
                async |browser| {
                    if browser == Browser::Chrome {
                        chrome.set(chrome.get() + 1);
                        return Some(ElySession::parse("key").unwrap());
                    }
                    None
                },
                async |_| {
                    asked.set(asked.get() + 1);
                    let account = serde_json::json!({"id": 7, "nickname": nickname});
                    Ok(serde_json::from_value(account).unwrap())
                },
                FAST,
            )
            .await;
            assert_eq!(result.is_ok(), ok, "{result:?}");
            assert_eq!((opened.get(), chrome.get(), asked.get()), (1, 1, 1));
            let sites = site_accounts_at(auth).unwrap();
            assert_eq!(sites.links.contains_key("Musek"), ok, "{sites:?}");
        }
    }
}
