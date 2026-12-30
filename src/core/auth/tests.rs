//! The login against a local server.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use super::dto::DeviceCode;
use super::error::AuthError;
use super::get_profile::{Urls, get_profile_from};
use super::login::{poll_device_code_at, request_device_code_from};
use super::store::load_tokens_at;

/// Closes the connection without an answer.
const LOST: (u16, &str) = (0, "");
const PENDING: (u16, &str) = (400, r#"{"error":"authorization_pending"}"#);
const TOKENS: (u16, &str) = (200, r#"{"access_token":"a","refresh_token":"r"}"#);

fn serve(answers: Vec<(u16, &'static str)>) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&requests);
    std::thread::spawn(move || {
        for (status, body) in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let line = line.trim().to_lowercase();
                if line.is_empty() {
                    break;
                }
                if let Some(value) = line.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            counter.fetch_add(1, Ordering::SeqCst);
            if (status, body) != LOST {
                let length = body.len();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                );
            }
        }
    });
    (url, requests)
}

fn device(expires_in: Option<u64>) -> DeviceCode {
    DeviceCode {
        device_code: "d".into(),
        user_code: "u".into(),
        verification_uri: "v".into(),
        interval: 1,
        expires_in,
    }
}

#[tokio::test]
async fn the_lifetime_of_the_code_is_read() {
    let with = r#"{"device_code":"d","user_code":"u","verification_uri":"v","interval":5,"expires_in":900}"#;
    let without = r#"{"device_code":"d","user_code":"u","verification_uri":"v"}"#;
    let (url, _) = serve(vec![(200, with), (200, without)]);
    for expires_in in [Some(900), None] {
        let device = request_device_code_from(&url).await.unwrap();
        assert_eq!((device.interval, device.expires_in), (5, expires_in));
    }
}

#[tokio::test]
async fn a_lost_connection_does_not_end_the_login() {
    let dir = tempfile::tempdir().unwrap();
    let (url, requests) = serve(vec![LOST, (502, "<html>"), PENDING, TOKENS]);
    let tokens = poll_device_code_at(&url, Some(dir.path()), &device(None)).await;
    assert_eq!(tokens.unwrap().refresh_token, "r");
    assert_eq!(requests.load(Ordering::SeqCst), 4);
    let saved = load_tokens_at(Some(dir.path())).unwrap().unwrap();
    assert_eq!(saved.access_token, "a");
}

#[tokio::test]
async fn a_refusal_ends_the_login_at_once() {
    let dir = tempfile::tempdir().unwrap();
    for (answer, expected) in [
        (
            r#"{"error":"authorization_declined","error_description":"no"}"#,
            "device code error: authorization_declined: no",
        ),
        (r#"{"error":"expired_token"}"#, "device code expired"),
        ("<html>", "http status 400: <html>"),
    ] {
        let (url, requests) = serve(vec![(400, answer), TOKENS]);
        let tokens = poll_device_code_at(&url, Some(dir.path()), &device(None)).await;
        assert_eq!(tokens.unwrap_err().to_string(), expected);
        assert_eq!(requests.load(Ordering::SeqCst), 1);
    }
    assert!(load_tokens_at(Some(dir.path())).unwrap().is_none());
}

#[tokio::test]
async fn without_a_network_the_login_ends_with_the_code() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let gone = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let started = Instant::now();
    let tokens = poll_device_code_at(&gone, None, &device(Some(2))).await;
    assert!(matches!(tokens, Err(AuthError::DeviceCodeExpired)));
    assert!(started.elapsed().as_secs() >= 2);
}

async fn profile(answers: Vec<(u16, &'static str)>) -> Result<String, AuthError> {
    let (url, _) = serve(answers);
    let urls = Urls {
        xbl: &url,
        xsts: &url,
        mc_login: &url,
        mc_profile: &url,
    };
    let profile = get_profile_from(&urls, "ms").await?;
    Ok(profile.username)
}

const XBL: (u16, &str) = (
    200,
    r#"{"Token":"t","DisplayClaims":{"xui":[{"uhs":"h"}]}}"#,
);

#[tokio::test]
async fn a_profile_is_read_through_all_the_services() {
    let answers = vec![
        XBL,
        (200, r#"{"Token":"t"}"#),
        (200, r#"{"access_token":"mc","expires_in":86400}"#),
        (200, r#"{"id":"uuid","name":"Steve"}"#),
    ];
    assert_eq!(profile(answers).await.unwrap(), "Steve");
}

#[tokio::test]
async fn a_refusal_of_xbox_keeps_its_number() {
    let child = r#"{"Identity":"0","XErr":2148916238,"Message":"","Redirect":"https://start.ui.xboxlive.com/AddChildToFamily"}"#;
    let error = profile(vec![XBL, (401, child)]).await.unwrap_err();
    assert!(matches!(error, AuthError::Xbox(2_148_916_238)), "{error:?}");
    let first_step = profile(vec![(401, r#"{"XErr":2148916999}"#)]).await;
    let error = first_step.unwrap_err().to_string();
    assert!(error.contains("2148916999"), "{error}");
    for body in ["", r#"{"XErr":0}"#, r#"{"Message":"no"}"#] {
        let error = profile(vec![XBL, (401, body)]).await.unwrap_err();
        assert!(matches!(error, AuthError::Http(_)), "{error:?}");
        assert!(error.to_string().contains("401"), "{error}");
    }
}
