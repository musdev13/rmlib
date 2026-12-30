use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// Gives every request the same answer and counts them.
fn serve(status: &'static str, body: &'static str) -> (Servers, Arc<AtomicUsize>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut reader = BufReader::new(stream.unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            seen.fetch_add(1, Ordering::SeqCst);
            write!(
                reader.get_mut(),
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let servers = Servers {
        oauth: url.clone(),
        auth: url,
    };
    (servers, count)
}

fn saved(dir: &Path, access_token: &str, refresh_token: Option<&str>) -> Profile {
    let profile = Profile {
        username: "Musek".into(),
        uuid: Some("id".into()),
        access_token: access_token.into(),
        client_token: Some("client".into()),
        xuid: None,
        has_license: None,
        refresh_token: refresh_token.map(Into::into),
        expires_at: Some(0),
    };
    save_profile_at(Some(dir), ProfileKind::Ely, &profile).unwrap();
    profile
}

async fn renew(dir: &Path, servers: &Servers) -> Result<Profile, ProfileError> {
    refresh_with(Some(dir), ProfileKind::Ely, "Musek", servers).await
}

fn stored(dir: &Path) -> Profile {
    load(Some(dir), ProfileKind::Ely, "Musek").unwrap()
}

#[tokio::test]
async fn an_expired_password_token_is_renewed() {
    let dir = tempfile::tempdir().unwrap();
    saved(dir.path(), "old", None);
    let (servers, _) = serve(
        "200 OK",
        r#"{"accessToken":"new","clientToken":"client","selectedProfile":{"id":"id2","name":"M"}}"#,
    );
    let profile = renew(dir.path(), &servers).await.unwrap();
    assert_eq!(profile.access_token, "new");
    assert_eq!(profile.uuid.as_deref(), Some("id2"));
    assert!(!profile_needs_refresh(&profile, ProfileKind::Ely));
    assert_eq!(stored(dir.path()), profile);
}

#[tokio::test]
async fn oauth_keeps_or_rotates_the_refresh_token() {
    for (body, expected) in [
        (r#"{"access_token":"new","expires_in":-31535999}"#, "old-r"),
        (r#"{"access_token":"new","refresh_token":"new-r"}"#, "new-r"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        saved(dir.path(), "old", Some("old-r"));
        let (servers, _) = serve("200 OK", body);
        let profile = renew(dir.path(), &servers).await.unwrap();
        assert_eq!(profile.refresh_token.as_deref(), Some(expected));
        assert_eq!(stored(dir.path()), profile);
    }
}

#[tokio::test]
async fn a_refusal_asks_to_sign_in_unless_the_token_still_works() {
    let refusals = [
        (Some("r"), "400 Bad Request", r#"{"error":"invalid_grant"}"#),
        (
            Some("r"),
            "401 Unauthorized",
            r#"{"error":"invalid_request","message":"The refresh token is invalid."}"#,
        ),
        (
            None,
            "401 Unauthorized",
            r#"{"error":"ForbiddenOperationException"}"#,
        ),
    ];
    for (refresh_token, status, body) in refusals {
        let dir = tempfile::tempdir().unwrap();
        let (servers, _) = serve(status, body);
        saved(dir.path(), "old", refresh_token);
        let error = renew(dir.path(), &servers).await.unwrap_err();
        assert!(matches!(error, ProfileError::SignInAgain(_)), "{error}");

        let exp = now_secs() + 600;
        let claims = URL_SAFE_NO_PAD.encode(format!(r#"{{"exp":{exp}}}"#));
        saved(dir.path(), &format!("h.{claims}.s"), refresh_token);
        let profile = renew(dir.path(), &servers).await.unwrap();
        assert_eq!(profile.expires_at, Some(exp));
    }
}

#[tokio::test]
async fn a_temporary_failure_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let before = saved(dir.path(), "old", Some("r"));
    let (broken, _) = serve("500 Internal Server Error", "{}");
    let gone = Servers {
        oauth: "http://127.0.0.1:1".into(),
        auth: "http://127.0.0.1:1".into(),
    };
    for servers in [broken, gone] {
        let error = renew(dir.path(), &servers).await.unwrap_err();
        assert!(matches!(error, ProfileError::Auth(_)), "{error}");
        assert_eq!(stored(dir.path()), before);
    }
}

#[tokio::test]
async fn two_renewals_make_one_request() {
    let dir = tempfile::tempdir().unwrap();
    saved(dir.path(), "old", Some("r"));
    let (servers, count) = serve("200 OK", r#"{"access_token":"new","expires_in":90000}"#);
    let (a, b) = tokio::join!(renew(dir.path(), &servers), renew(dir.path(), &servers));
    assert_eq!(a.unwrap(), b.unwrap());
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_eq!(
        list_profiles_at(Some(dir.path()), ProfileKind::Ely).unwrap(),
        ["Musek"]
    );
}

#[tokio::test]
async fn an_endless_token_is_kept_unless_it_was_revoked() {
    let endless = format!("h.{}.s", URL_SAFE_NO_PAD.encode(r#"{"sub":"ely|1"}"#));
    let dir = tempfile::tempdir().unwrap();
    let (servers, _) = serve(
        "401 Unauthorized",
        r#"{"error":"ForbiddenOperationException"}"#,
    );
    saved(dir.path(), &endless, None);
    let profile = renew(dir.path(), &servers).await.unwrap();
    assert_eq!(profile.access_token, endless);
    assert!(!profile_needs_refresh(&profile, ProfileKind::Ely));

    let (servers, _) = serve("400 Bad Request", r#"{"error":"invalid_grant"}"#);
    saved(dir.path(), &endless, Some(&endless));
    let error = renew(dir.path(), &servers).await.unwrap_err();
    assert!(matches!(error, ProfileError::SignInAgain(_)), "{error}");
}
