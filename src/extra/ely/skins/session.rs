use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use reqwest::header::HeaderValue;
use serde::{Deserialize, Serialize};

use super::error::ElySkinsError;
use crate::core::secret::{self, SecretError};

/// Environment variable holding the account key.
pub const ELY_COOKIE_ENV: &str = "ELY_COOKIE";
/// The current session.
const FILE_NAME: &str = "ely-site.json";
/// All saved accounts and what they are linked to.
const SITES_FILE_NAME: &str = "ely-sites.json";

/// Ely.by website session: the value of the site's `identity` cookie.
///
/// It gives full access to the account on the site and is unrelated to the game token
/// returned by [`login`](crate::extra::ely::login). `Debug` does not print it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElySession {
    identity: String,
}

impl fmt::Debug for ElySession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ElySession(<hidden>)")
    }
}

/// The key in a copied request, which is a command with the cookies in quotes.
fn copied_key(command: &str) -> Option<&str> {
    let start = command
        .match_indices("identity=")
        // Not the end of another name
        .find(|(at, _)| {
            let before = command[..*at].chars().next_back();
            before.is_some_and(|c| c.is_whitespace() || ";'\":".contains(c))
        })
        .map(|(at, name)| at + name.len())
        .or_else(|| {
            let name = "\"identity\", \"";
            Some(command.find(name)? + name.len())
        })?;
    let value = &command[start..];
    let end = value.find(|c: char| c.is_whitespace() || ";'\"".contains(c));
    Some(&value[..end.unwrap_or(value.len())])
}

impl ElySession {
    /// Accepts the bare key, `identity=KEY`, a whole `Cookie` header containing it, or
    /// a request to the site as the developer tools of a browser copy it: for curl in
    /// bash or `cmd`, or for PowerShell.
    pub fn parse(input: &str) -> Result<Self, ElySkinsError> {
        let input = input.trim();
        let copied = ["curl", "$session", "Invoke-WebRequest"]
            .iter()
            .any(|start| input.starts_with(start));
        let key = if copied {
            // `cmd` has a caret before every special character
            let plain = input.replace('^', "");
            let key = copied_key(&plain).ok_or_else(|| {
                ElySkinsError::InvalidArgument(
                    "the copied request has no `identity` cookie: sign in to https://ely.by \
                     in the browser and copy a request of that site"
                        .into(),
                )
            })?;
            key.to_string()
        } else {
            let pair = |pair: &str| Some(pair.trim().strip_prefix("identity=")?.to_string());
            let key = input.split(';').find_map(pair);
            key.unwrap_or_else(|| input.to_string()).trim().to_string()
        };
        let valid = !key.is_empty()
            && key
                .bytes()
                .all(|b| b.is_ascii_graphic() && !matches!(b, b';' | b',' | b'"' | b'\\'));
        if !valid {
            return Err(ElySkinsError::InvalidArgument(
                "the Ely.by key must be the value of the `identity` cookie".into(),
            ));
        }
        Ok(Self { identity: key })
    }

    pub(super) fn cookie_header(&self) -> Result<HeaderValue, ElySkinsError> {
        let mut value = HeaderValue::from_str(&format!("identity={}", self.identity))
            .map_err(|_| ElySkinsError::InvalidArgument("malformed Ely.by key".into()))?;
        value.set_sensitive(true);
        Ok(value)
    }
}

/// Path of the saved session; `None` uses `auth_path` from the config.
pub fn session_path_at(auth_dir: Option<&Path>) -> Result<PathBuf, ElySkinsError> {
    let dir = match auth_dir {
        Some(dir) => dir.to_path_buf(),
        None => crate::core::config::Paths::load()?.auth_pathbuf(),
    };
    Ok(dir.join(FILE_NAME))
}

/// Read a file that holds keys. What the parser says about it is not passed on:
/// it may quote the file.
fn read_secret<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, ElySkinsError> {
    secret::read(path).map_err(|e| match e {
        SecretError::Json(_) => damaged(path),
        e => e.into(),
    })
}

fn damaged(path: &Path) -> ElySkinsError {
    ElySkinsError::Unreadable(format!("{} is damaged; sign in again", path.display()))
}

fn write_secret<T: Serialize>(path: &Path, value: &T) -> Result<(), ElySkinsError> {
    Ok(secret::write(path, value)?)
}

/// Files of a closed password store are whole, so a new login must not take their place.
fn check_store(auth_dir: Option<&Path>) -> Result<(), ElySkinsError> {
    let path = session_path_at(auth_dir)?;
    let sites = path.with_file_name(SITES_FILE_NAME);
    let session = secret::read::<ElySession>(&path).err();
    let list = secret::read::<SitesFile>(&sites).err();
    for error in [session, list].into_iter().flatten() {
        if let SecretError::Closed(message) = error {
            return Err(ElySkinsError::Unreadable(message));
        }
    }
    Ok(())
}

/// Save the current session, readable only by its owner on Unix.
///
/// It replaces the current one; [`add_site_at`] also keeps it in the list of accounts.
pub fn save_session_at(
    auth_dir: Option<&Path>,
    session: &ElySession,
) -> Result<PathBuf, ElySkinsError> {
    let path = session_path_at(auth_dir)?;
    write_secret(&path, session)?;
    Ok(path)
}

/// The current session.
pub fn load_session_at(auth_dir: Option<&Path>) -> Result<Option<ElySession>, ElySkinsError> {
    let path = session_path_at(auth_dir)?;
    read_secret::<ElySession>(&path)?
        .map(|saved| ElySession::parse(&saved.identity).map_err(|_| damaged(&path)))
        .transpose()
}

/// Forget the current session. Returns `false` if there was none.
///
/// The other accounts stay, and none of them becomes current.
/// A session that cannot be read is forgotten too; such a list of accounts stays as it is.
pub fn delete_session_at(auth_dir: Option<&Path>) -> Result<bool, ElySkinsError> {
    let path = session_path_at(auth_dir)?;
    let mut sites = match Sites::read(auth_dir) {
        Err(ElySkinsError::Unreadable(_)) => return Ok(secret::remove(&path)?),
        sites => sites?,
    };
    // Which account it was is unknown, unless there is only one
    if sites.unreadable
        && let [only] = sites.file.accounts.as_slice()
    {
        sites.current = Some(only.name.clone());
    }
    if let Some(current) = sites.current.take() {
        sites.drop_account(&current);
        sites.write(auth_dir)?;
    }
    Ok(secret::remove(&path)?)
}

#[derive(Clone, Serialize, Deserialize)]
struct Account {
    name: String,
    /// Its number on the site, once it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<u64>,
    #[serde(flatten)]
    session: ElySession,
}

#[derive(Default, Serialize, Deserialize)]
struct SitesFile {
    #[serde(default)]
    accounts: Vec<Account>,
    /// Name of an Ely.by game profile to the name of a site account.
    #[serde(default)]
    links: BTreeMap<String, String>,
}

/// Both files read together.
struct Sites {
    file: SitesFile,
    /// Name of the current account.
    current: Option<String>,
    /// There is a current session, but it cannot be read.
    unreadable: bool,
}

impl Sites {
    fn read(auth_dir: Option<&Path>) -> Result<Self, ElySkinsError> {
        let (current, unreadable) = match load_session_at(auth_dir) {
            Err(ElySkinsError::Unreadable(_)) => (None, true),
            current => (current?, false),
        };
        let path = session_path_at(auth_dir)?.with_file_name(SITES_FILE_NAME);
        let mut file: SitesFile = read_secret(&path)?.unwrap_or_default();
        // A session that is not in the list is from an older version, or was saved alone
        let current = current.map(|session| {
            if let Some(known) = file.accounts.iter().find(|a| a.session == session) {
                return known.name.clone();
            }
            let taken = |name: &str| file.accounts.iter().any(|a| a.name == name);
            let mut name = String::new();
            let mut n = 1;
            while taken(&name) {
                n += 1;
                name = format!("#{n}");
            }
            file.accounts.push(Account {
                name: name.clone(),
                id: None,
                session,
            });
            name
        });
        Ok(Self {
            file,
            current,
            unreadable,
        })
    }

    /// A list that cannot be read holds other accounts too: it is kept under another name.
    fn read_or_set_aside(auth_dir: Option<&Path>) -> Result<Self, ElySkinsError> {
        match Self::read(auth_dir) {
            Err(ElySkinsError::Unreadable(_)) => {
                let path = session_path_at(auth_dir)?.with_file_name(SITES_FILE_NAME);
                let mut n = 1;
                let mut kept = path.with_file_name("ely-sites.unreadable.json");
                while kept.exists() {
                    n += 1;
                    kept = path.with_file_name(format!("ely-sites.unreadable-{n}.json"));
                }
                std::fs::rename(&path, kept)?;
                Self::read(auth_dir)
            }
            sites => sites,
        }
    }

    fn write(&self, auth_dir: Option<&Path>) -> Result<(), ElySkinsError> {
        let path = session_path_at(auth_dir)?.with_file_name(SITES_FILE_NAME);
        write_secret(&path, &self.file)
    }

    fn find(&self, name: &str) -> Result<&Account, ElySkinsError> {
        let found = self.file.accounts.iter().find(|a| a.name == name);
        found.ok_or_else(|| {
            ElySkinsError::NotAuthenticated(format!("no saved site account named {name:?}"))
        })
    }

    fn drop_account(&mut self, name: &str) {
        self.file.accounts.retain(|a| a.name != name);
        self.file.links.retain(|_, site| site != name);
    }

    /// Gives the account `from` the name `to`, with its links.
    fn rename(&mut self, from: &str, to: &str) {
        for account in &mut self.file.accounts {
            if account.name == from {
                account.name = to.into();
            }
        }
        for site in self.file.links.values_mut() {
            if site == from {
                *site = to.into();
            }
        }
    }
}

/// A name that stands for an account whose user name on the site is not known yet.
pub fn is_unnamed_site(name: &str) -> bool {
    name.is_empty() || name.starts_with('#')
}

/// The saved accounts of the site, without their keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SiteAccounts {
    /// User names on the site; see [`is_unnamed_site`].
    pub names: Vec<String>,
    pub current: Option<String>,
    /// Name of an Ely.by game profile to the name of a site account.
    pub links: BTreeMap<String, String>,
}

pub fn site_accounts_at(auth_dir: Option<&Path>) -> Result<SiteAccounts, ElySkinsError> {
    let sites = Sites::read(auth_dir)?;
    Ok(SiteAccounts {
        names: sites.file.accounts.into_iter().map(|a| a.name).collect(),
        current: sites.current,
        links: sites.file.links,
    })
}

/// The session of the saved account `name`.
pub fn site_session_at(auth_dir: Option<&Path>, name: &str) -> Result<ElySession, ElySkinsError> {
    let sites = Sites::read(auth_dir)?;
    ElySession::parse(&sites.find(name)?.session.identity)
}

/// Save the session of the account `name` and make it current.
///
/// An account of the same name gets the new key.
/// A list of accounts that cannot be read is renamed to `ely-sites.unreadable.json`.
/// Fails while the password store with the key of the files is closed.
pub fn add_site_at(
    auth_dir: Option<&Path>,
    name: &str,
    session: &ElySession,
) -> Result<PathBuf, ElySkinsError> {
    check_store(auth_dir)?;
    let mut sites = Sites::read_or_set_aside(auth_dir)?;
    // The same key under another name is the same account
    let same = sites.file.accounts.iter().find(|a| a.session == *session);
    if let Some(old) = same.map(|a| a.name.clone())
        && old != name
    {
        sites.file.accounts.retain(|a| a.name != name);
        sites.rename(&old, name);
    }
    match sites.file.accounts.iter_mut().find(|a| a.name == name) {
        Some(account) => {
            // A name can be taken by somebody else after a change
            if account.session != *session {
                account.id = None;
            }
            account.session = session.clone();
        }
        None => sites.file.accounts.push(Account {
            name: name.into(),
            id: None,
            session: session.clone(),
        }),
    }
    sites.write(auth_dir)?;
    save_session_at(auth_dir, session)
}

/// Give the current account its user name, if it has none yet.
pub fn name_current_site_at(auth_dir: Option<&Path>, name: &str) -> Result<(), ElySkinsError> {
    let sites = Sites::read(auth_dir)?;
    let Some(current) = sites.current.as_deref().filter(|c| is_unnamed_site(c)) else {
        return Ok(());
    };
    let session = sites.find(current)?.session.clone();
    add_site_at(auth_dir, name, &session).map(drop)
}

/// The number of the account `name`, as in `https://ely.by/u<number>`, if it was saved.
pub fn site_id_at(auth_dir: Option<&Path>, name: &str) -> Result<Option<u64>, ElySkinsError> {
    Ok(Sites::read(auth_dir)?.find(name)?.id)
}

/// Keep the number [`whoami`](super::ElySkins::whoami) gave for `name`.
pub fn remember_site_id_at(
    auth_dir: Option<&Path>,
    name: &str,
    id: u64,
) -> Result<(), ElySkinsError> {
    let mut sites = Sites::read(auth_dir)?;
    sites.find(name)?;
    for account in &mut sites.file.accounts {
        if account.name == name {
            account.id = Some(id);
        }
    }
    sites.write(auth_dir)
}

/// Make the saved account `name` current.
pub fn select_site_at(auth_dir: Option<&Path>, name: &str) -> Result<(), ElySkinsError> {
    check_store(auth_dir)?;
    let sites = Sites::read(auth_dir)?;
    let session = sites.find(name)?.session.clone();
    // Keeps the one that was current, if only the old file had it
    sites.write(auth_dir)?;
    save_session_at(auth_dir, &session).map(drop)
}

/// Forget the saved account `name`; if it was current, the first of the others becomes so.
/// Returns `false` if there was none.
pub fn forget_site_at(auth_dir: Option<&Path>, name: &str) -> Result<bool, ElySkinsError> {
    let mut sites = Sites::read(auth_dir)?;
    if sites.find(name).is_err() {
        return Ok(false);
    }
    let was_current = sites.unreadable || sites.current.as_deref() == Some(name);
    sites.drop_account(name);
    sites.write(auth_dir)?;
    if was_current {
        match sites.file.accounts.first() {
            Some(next) => drop(save_session_at(auth_dir, &next.session)?),
            None => drop(secret::remove(&session_path_at(auth_dir)?)?),
        }
    }
    Ok(true)
}

/// Say which site account belongs to the Ely.by game profile, or that none does.
///
/// Only a saved Ely.by profile can be linked: not a Microsoft one or an offline name.
#[cfg(feature = "profiles")]
pub fn link_site_at(
    auth_dir: Option<&Path>,
    profile: &str,
    site: Option<&str>,
) -> Result<(), ElySkinsError> {
    let mut sites = Sites::read(auth_dir)?;
    match site {
        Some(name) => {
            use crate::extra::profiles::{ProfileKind, list_profiles_at};
            let saved = list_profiles_at(auth_dir, ProfileKind::Ely)
                .map_err(|e| ElySkinsError::InvalidArgument(e.to_string()))?;
            if !saved.iter().any(|p| p == profile) {
                return Err(ElySkinsError::InvalidArgument(format!(
                    "{profile:?} is not a saved Ely.by account"
                )));
            }
            sites.find(name)?;
            sites.file.links.insert(profile.into(), name.into());
        }
        None => drop(sites.file.links.remove(profile)),
    }
    sites.write(auth_dir)
}

/// Remove the link of a game profile that is being deleted.
#[cfg(feature = "profiles")]
pub(crate) fn unlink_profile_at(
    auth_dir: Option<&Path>,
    profile: &str,
) -> Result<(), ElySkinsError> {
    let mut sites = Sites::read(auth_dir)?;
    if sites.file.links.remove(profile).is_some() {
        sites.write(auth_dir)?;
    }
    Ok(())
}

/// Find a session: the explicit key first, then [`ELY_COOKIE_ENV`], then the saved one.
pub fn resolve_session(
    explicit: Option<&str>,
    auth_dir: Option<&Path>,
) -> Result<ElySession, ElySkinsError> {
    if let Some(key) = explicit {
        return ElySession::parse(key);
    }
    if let Ok(key) = std::env::var(ELY_COOKIE_ENV)
        && !key.trim().is_empty()
    {
        return ElySession::parse(&key);
    }
    load_session_at(auth_dir)?.ok_or_else(|| {
        ElySkinsError::NotAuthenticated(format!(
            "import one from a browser, set {ELY_COOKIE_ENV}, or pass the key directly"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "profiles")]
    use crate::extra::profiles::{Profile, ProfileKind, delete_profile_at, save_profile_at};

    #[test]
    fn accepts_key_pair_and_header() {
        for input in ["abc%3D", " identity=abc%3D\n", "a=b; identity=abc%3D; c=d"] {
            assert_eq!(ElySession::parse(input).unwrap().identity, "abc%3D");
        }
        for input in [
            "curl 'https://ely.by/' \\\n  -H 'accept: */*' \\\n  -b 'my_identity=no; PHPSESSID=x; identity=abc%3D' \\\n  -H 'x: y'",
            "curl 'https://ely.by/' --compressed -H 'Cookie: identity=abc%3D; PHPSESSID=x'",
            "curl ^\"https://ely.by/^\" ^\n  -b ^\"PHPSESSID=x; identity=abc^%^3D^\" ^\n  -H ^\"x: y^\"",
            "$session = New-Object Microsoft.PowerShell.Commands.WebRequestSession\n$session.Cookies.Add((New-Object System.Net.Cookie(\"identity\", \"abc%3D\", \"/\", \"ely.by\")))",
        ] {
            assert_eq!(ElySession::parse(input).unwrap().identity, "abc%3D");
        }
        let signed_out = ElySession::parse("curl 'https://ely.by/' -b 'PHPSESSID=secret'");
        let error = signed_out.unwrap_err().to_string();
        assert!(error.contains("sign in") && !error.contains("secret"));
        for input in ["", "identity=", "a=b; c=d", "line\nbreak", "ключ"] {
            assert!(ElySession::parse(input).is_err(), "{input:?}");
        }
    }

    fn key(k: &str) -> ElySession {
        ElySession::parse(k).unwrap()
    }

    #[test]
    fn the_old_file_is_taken_over() {
        let dir = tempfile::tempdir().unwrap();
        let auth = Some(dir.path());
        std::fs::write(dir.path().join(FILE_NAME), r#"{"identity":"old"}"#).unwrap();
        let all = site_accounts_at(auth).unwrap();
        assert_eq!(
            (all.names, all.current),
            (vec![String::new()], Some(String::new()))
        );
        add_site_at(auth, "new", &key("second")).unwrap();
        assert_eq!(site_session_at(auth, "").unwrap(), key("old"));
        assert_eq!(load_session_at(auth).unwrap(), Some(key("second")));
        select_site_at(auth, "").unwrap();
        name_current_site_at(auth, "first").unwrap();
        let all = site_accounts_at(auth).unwrap();
        assert_eq!(all.names, ["first", "new"]);
        assert_eq!(all.current.as_deref(), Some("first"));
        assert_eq!(load_session_at(auth).unwrap(), Some(key("old")));
        #[cfg(any(windows, target_os = "linux"))]
        for file in [FILE_NAME, SITES_FILE_NAME] {
            assert!(secret::is_encrypted(&dir.path().join(file)).unwrap());
        }
    }

    const UNREADABLE: [&str; 3] = [
        r#"{"encrypted":"elsewhere","data":"AAAA"}"#,
        "not json",
        r#"{"identity":""}"#,
    ];

    #[test]
    fn a_session_that_cannot_be_read_can_be_replaced_and_forgotten() {
        for text in UNREADABLE {
            let dir = tempfile::tempdir().unwrap();
            let auth = Some(dir.path());
            let damage = || std::fs::write(dir.path().join(FILE_NAME), text).unwrap();
            let names = || site_accounts_at(auth).unwrap().names;
            let current = || site_accounts_at(auth).unwrap().current;
            add_site_at(auth, "a", &key("ka")).unwrap();

            damage();
            let error = load_session_at(auth).unwrap_err();
            assert!(matches!(error, ElySkinsError::Unreadable(_)), "{error:?}");
            assert!(error.to_string().ends_with("sign in again"), "{error}");
            assert_eq!((names(), current()), (vec!["a".to_string()], None));
            add_site_at(auth, "b", &key("kb")).unwrap();
            assert_eq!(load_session_at(auth).unwrap(), Some(key("kb")));
            damage();
            select_site_at(auth, "a").unwrap();
            assert_eq!(current().as_deref(), Some("a"));

            damage();
            assert!(delete_session_at(auth).unwrap());
            assert_eq!(load_session_at(auth).unwrap(), None);
            assert_eq!(names(), ["a", "b"]);

            damage();
            assert!(forget_site_at(auth, "a").unwrap());
            assert_eq!(load_session_at(auth).unwrap(), Some(key("kb")));

            damage();
            assert!(delete_session_at(auth).unwrap());
            assert!(!delete_session_at(auth).unwrap());
            assert!(names().is_empty());
        }
    }

    #[test]
    fn a_list_that_cannot_be_read_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let auth = Some(dir.path());
        let content = |file: &str| std::fs::read_to_string(dir.path().join(file)).unwrap();
        for (text, kept) in [
            (UNREADABLE[0], "ely-sites.unreadable.json"),
            (UNREADABLE[1], "ely-sites.unreadable-2.json"),
        ] {
            add_site_at(auth, "a", &key("ka")).unwrap();
            std::fs::write(dir.path().join(SITES_FILE_NAME), text).unwrap();
            for error in [
                site_accounts_at(auth).map(drop).unwrap_err(),
                select_site_at(auth, "a").unwrap_err(),
                forget_site_at(auth, "a").map(drop).unwrap_err(),
            ] {
                assert!(matches!(error, ElySkinsError::Unreadable(_)), "{error:?}");
            }
            assert!(delete_session_at(auth).unwrap());
            assert_eq!(load_session_at(auth).unwrap(), None);
            assert_eq!(content(SITES_FILE_NAME), text);

            add_site_at(auth, "b", &key("kb")).unwrap();
            assert_eq!(site_accounts_at(auth).unwrap().names, ["b"]);
            assert_eq!(content(kept), text);
            forget_site_at(auth, "b").unwrap();
        }
    }

    #[cfg(feature = "profiles")]
    fn game(auth: Option<&Path>, kind: ProfileKind, name: &str) {
        let profile = Profile {
            username: name.into(),
            uuid: None,
            access_token: "t".into(),
            client_token: None,
            xuid: None,
            has_license: None,
            refresh_token: None,
            expires_at: None,
        };
        save_profile_at(auth, kind, &profile).unwrap();
    }

    #[test]
    fn files_of_a_closed_store_are_not_replaced() {
        for (session, list) in [
            (Some(secret::CLOSED), Some(secret::CLOSED)),
            (Some(secret::CLOSED), Some(UNREADABLE[1])),
            (Some(secret::CLOSED), None),
            (None, Some(secret::CLOSED)),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let auth = Some(dir.path());
            let content = |file: &str| std::fs::read_to_string(dir.path().join(file)).ok();
            add_site_at(auth, "a", &key("ka")).unwrap();
            for (file, text) in [(FILE_NAME, session), (SITES_FILE_NAME, list)] {
                if let Some(text) = text {
                    std::fs::write(dir.path().join(file), text).unwrap();
                }
            }
            let before = (content(FILE_NAME), content(SITES_FILE_NAME));
            for error in [
                add_site_at(auth, "b", &key("kb")).map(drop).unwrap_err(),
                select_site_at(auth, "a").unwrap_err(),
            ] {
                assert!(matches!(error, ElySkinsError::Unreadable(_)), "{error:?}");
                assert!(error.to_string().contains("unlock it"), "{error}");
            }
            assert_eq!((content(FILE_NAME), content(SITES_FILE_NAME)), before);
            assert_eq!(content("ely-sites.unreadable.json"), None);

            assert!(delete_session_at(auth).unwrap());
            assert_eq!(content(FILE_NAME), None);
            if list.is_some() {
                assert_eq!(content(SITES_FILE_NAME), before.1);
            }
        }
    }

    #[cfg(feature = "profiles")]
    #[test]
    fn only_saved_ely_accounts_are_linked() {
        let dir = tempfile::tempdir().unwrap();
        let auth = Some(dir.path());
        add_site_at(auth, "a", &key("ka")).unwrap();
        game(auth, ProfileKind::Ms, "official");
        crate::extra::profiles::add_offline_player_at(auth, "nameonly").unwrap();
        for other in ["official", "nameonly", "nobody"] {
            assert!(link_site_at(auth, other, Some("a")).is_err(), "{other}");
        }
        assert!(site_accounts_at(auth).unwrap().links.is_empty());
        // Deleting the game account takes its link along
        game(auth, ProfileKind::Ely, "player");
        link_site_at(auth, "player", Some("a")).unwrap();
        delete_profile_at(auth, ProfileKind::Ely, "player").unwrap();
        assert!(site_accounts_at(auth).unwrap().links.is_empty());
        assert_eq!(site_accounts_at(auth).unwrap().names, ["a"]);
    }

    #[cfg(feature = "profiles")]
    #[test]
    fn links_follow_their_account() {
        let dir = tempfile::tempdir().unwrap();
        let auth = Some(dir.path());
        add_site_at(auth, "a", &key("ka")).unwrap();
        add_site_at(auth, "b", &key("kb")).unwrap();
        game(auth, ProfileKind::Ely, "player");
        link_site_at(auth, "player", Some("b")).unwrap();
        assert!(link_site_at(auth, "player", Some("c")).is_err());
        assert_eq!(site_accounts_at(auth).unwrap().links["player"], "b");
        // A new key keeps the account and its link
        add_site_at(auth, "b", &key("kb2")).unwrap();
        assert_eq!(site_accounts_at(auth).unwrap().names, ["a", "b"]);
        assert_eq!(site_accounts_at(auth).unwrap().links["player"], "b");
        assert!(forget_site_at(auth, "b").unwrap());
        let all = site_accounts_at(auth).unwrap();
        assert!(all.links.is_empty());
        assert_eq!(all.current.as_deref(), Some("a"));
        assert_eq!(load_session_at(auth).unwrap(), Some(key("ka")));
        assert!(delete_session_at(auth).unwrap());
        assert!(!delete_session_at(auth).unwrap());
        assert_eq!(site_accounts_at(auth).unwrap(), SiteAccounts::default());
    }

    #[test]
    fn the_number_of_an_account_is_kept_with_its_key() {
        let dir = tempfile::tempdir().unwrap();
        let auth = Some(dir.path());
        assert!(site_id_at(auth, "a").is_err());
        assert!(remember_site_id_at(auth, "a", 7).is_err());
        add_site_at(auth, "a", &key("1")).unwrap();
        assert_eq!(site_id_at(auth, "a").unwrap(), None);
        remember_site_id_at(auth, "a", 7).unwrap();
        add_site_at(auth, "b", &key("2")).unwrap();
        // Saved again, and under a new name
        add_site_at(auth, "a", &key("1")).unwrap();
        add_site_at(auth, "c", &key("1")).unwrap();
        assert_eq!(site_id_at(auth, "c").unwrap(), Some(7));
        assert_eq!(site_id_at(auth, "b").unwrap(), None);
        add_site_at(auth, "c", &key("3")).unwrap();
        assert_eq!(site_id_at(auth, "c").unwrap(), None);
    }

    #[test]
    fn keys_stay_out_of_errors_and_others_eyes() {
        let dir = tempfile::tempdir().unwrap();
        let auth = Some(dir.path());
        add_site_at(auth, "a", &key("topsecret")).unwrap();
        #[cfg(unix)]
        for file in [FILE_NAME, SITES_FILE_NAME] {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(file))
                .unwrap()
                .permissions();
            assert_eq!(mode.mode() & 0o777, 0o600, "{file}");
        }
        std::fs::write(
            dir.path().join(SITES_FILE_NAME),
            r#"{"accounts":"topsecret"}"#,
        )
        .unwrap();
        let error = site_accounts_at(auth).unwrap_err();
        assert!(!format!("{error} {error:?}").contains("topsecret"));
    }

    #[test]
    fn debug_hides_the_key() {
        let session = ElySession::parse("secret").unwrap();
        let client = crate::extra::ely::skins::ElySkins::new(session.clone());
        assert!(!format!("{session:?} {client:?}").contains("secret"));
    }
}
