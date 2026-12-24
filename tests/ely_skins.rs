#![cfg(feature = "ely")]

mod common;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};

use common::{HomeGuard, TempDir};
use rmlib::extra::ely::skins::browser::{Browser, import_session};
use rmlib::extra::ely::skins::*;
use rusqlite::Connection;

struct Request {
    /// Method and target, e.g. `GET /skins?page=1`.
    line: String,
    head: String,
    body: Vec<u8>,
}

struct Server {
    url: String,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl Server {
    /// `respond` returns the status, extra headers and body for a request line.
    fn start(respond: impl Fn(&str) -> (u16, String, Vec<u8>) + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&requests);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let request = read_request(&mut stream);
                let (status, headers, body) = respond(&request.line);
                log.lock().unwrap().push(request);
                let head = format!(
                    "HTTP/1.1 {status} X\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        Self { url, requests }
    }

    fn client(&self) -> ElySkins {
        ElySkins::new(ElySession::parse("secret-key").unwrap()).with_base_url(&self.url)
    }

    fn lines(&self) -> Vec<String> {
        let requests = self.requests.lock().unwrap();
        requests.iter().map(|r| r.line.clone()).collect()
    }

    fn body_of(&self, line: &str) -> String {
        let requests = self.requests.lock().unwrap();
        let request = requests.iter().find(|r| r.line == line).unwrap();
        String::from_utf8_lossy(&request.body).into_owned()
    }
}

fn read_request(stream: &mut TcpStream) -> Request {
    let mut data = Vec::new();
    let mut buffer = [0; 4096];
    let end = loop {
        let n = stream.read(&mut buffer).unwrap();
        assert!(n > 0, "connection closed early");
        data.extend_from_slice(&buffer[..n]);
        if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
    };
    let head = String::from_utf8(data[..end].to_vec())
        .unwrap()
        .to_lowercase();
    let length = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length: "))
        .map_or(0, |n| n.parse().unwrap());
    while data.len() < end + length {
        let n = stream.read(&mut buffer).unwrap();
        assert!(n > 0, "connection closed early");
        data.extend_from_slice(&buffer[..n]);
    }
    let line = String::from_utf8_lossy(&data[..end]).into_owned();
    let line = line.lines().next().unwrap().trim_end_matches(" HTTP/1.1");
    Request {
        line: line.to_string(),
        head,
        body: data[end..].to_vec(),
    }
}

fn ok(body: impl Into<Vec<u8>>) -> (u16, String, Vec<u8>) {
    (200, String::new(), body.into())
}

fn user_page(id: u64, skin: u64) -> (u16, String, Vec<u8>) {
    ok(format!(
        r#"<script>alight.service.currentUser = {{"id":{id},"nickname":"Me","skin":{{"id":{skin},"skin_url":null}}}};</script>"#
    ))
}

fn skin_page(id: u64, uploader: u64) -> (u16, String, Vec<u8>) {
    ok(format!(
        r##"alight.service.skin = {{"id":{id},"skin_url":"u","name":"Old","description":null,
        "uploader":{{"id":{uploader},"nickname":"U"}},"is_slim":true,"tags":["a","b"],
        "kind":8,"color":"#3c8c78"}};"##
    ))
}

const PAGE: &str = r#"{"items":[{"id":5,"skin_url":"u","color":null,"tags":["x"]}],"total_items":1,
    "limit":40,"first":1,"previous":1,"current":1,"next":2,"last":1}"#;

fn png() -> Vec<u8> {
    b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x40".to_vec()
}

#[tokio::test]
async fn list_sends_filters_and_no_cookie() {
    let server = Server::start(|_| ok(PAGE));
    let filter = SkinFilter {
        page: 2,
        sort: Some(SkinSort::Time),
        skin_type: Some(SkinType::Slim),
        kind: Some(SkinKind::Fantasy),
        tags: vec!["a b".into(), "c".into()],
        color: Some("#3c8c78".into()),
        uploader: Some("Me".into()),
        sensitive: true,
    };
    let page = server.client().list(&filter).await.unwrap();
    assert_eq!(page.items[0].id, 5);
    assert_eq!(
        server.lines(),
        [
            "GET /api/legacy/skins?page=2&sort=time&type=slim&kind=Fantasy&color=3c8c78\
             &showSensitiveContent=1&tags%5B%5D=a+b&tags%5B%5D=c&uploader=Me"
        ]
    );
    let requests = server.requests.lock().unwrap();
    assert!(!requests[0].head.contains("cookie:"));
    assert!(requests[0].head.contains("x-requested-with"));
}

#[tokio::test]
async fn whoami_sends_cookie_and_rejects_guests() {
    let server = Server::start(|_| user_page(0, 0));
    let error = server.client().whoami().await.unwrap_err();
    assert!(matches!(error, ElySkinsError::NotAuthenticated(_)));
    {
        let requests = server.requests.lock().unwrap();
        assert!(requests[0].head.contains("cookie: identity=secret-key"));
        assert!(!requests[0].head.contains("x-requested-with"));
    }
    let anonymous = ElySkins::anonymous().with_base_url(&server.url);
    let error = anonymous.whoami().await.unwrap_err();
    assert!(matches!(error, ElySkinsError::NotAuthenticated(_)));
    assert_eq!(server.lines().len(), 1, "no request without a session");
}

#[tokio::test]
async fn cookie_is_dropped_on_redirect_to_another_origin() {
    let other = Server::start(|_| user_page(1, 0));
    let location = format!("Location: {}/skins\r\n", other.url);
    let server = Server::start(move |_| (302, location.clone(), Vec::new()));
    server.client().whoami().await.unwrap();
    let requests = other.requests.lock().unwrap();
    assert!(
        !requests[0].head.contains("cookie:"),
        "{}",
        requests[0].head
    );
}

#[tokio::test]
async fn mine_and_stored_use_the_account() {
    let server = Server::start(|line| {
        if line.starts_with("GET /skins/stored") {
            ok(format!("alight.service.skins = {PAGE};"))
        } else if line.starts_with("GET /api/") {
            ok(PAGE)
        } else {
            user_page(1, 0)
        }
    });
    let filter = SkinFilter::default();
    server.client().mine(&filter).await.unwrap();
    server.client().stored(&filter).await.unwrap();
    assert_eq!(
        server.lines(),
        [
            "GET /skins",
            "GET /api/legacy/skins?page=1&uploader=Me",
            "GET /skins",
            "GET /skins/stored?page=1",
        ]
    );
}

#[tokio::test]
async fn info_download_and_suggestions() {
    let server = Server::start(|line| match line {
        "GET /skins/s7" => skin_page(7, 1),
        "GET /skins/s7/download?format=convert" => ok(png()),
        "GET /skins/s7/download?format=original" => ok("<html>"),
        "GET /api/legacy/tags?term=an" => ok(r#"["Anime"]"#),
        "GET /api/legacy/search?term=no" => {
            ok(r#"[{"nickname":"Note","href":"/u1","skin_url":"u","lastAction":5}]"#)
        }
        _ => (404, String::new(), Vec::new()),
    });
    let client = ElySkins::anonymous().with_base_url(&server.url);
    let skin = client.info(7).await.unwrap();
    assert_eq!(
        SkinKind::from_id(skin.kind.unwrap()),
        Some(SkinKind::Fantasy)
    );
    assert!(matches!(
        client.info(8).await,
        Err(ElySkinsError::NotFound(_))
    ));
    assert_eq!(
        client.download(7, SkinFormat::Convert).await.unwrap(),
        png()
    );
    assert!(client.download(7, SkinFormat::Original).await.is_err());
    assert_eq!(client.tags("an").await.unwrap(), ["Anime"]);
    assert_eq!(client.users("no").await.unwrap()[0].last_action, Some(5));
}

#[tokio::test]
async fn upload_reports_ownership() {
    for (url, mine) in [("/skins/s7/edit", true), ("/skins/s7", false)] {
        let server = Server::start(move |line| {
            if line.starts_with("POST") {
                ok(format!(r#"{{"error":"success_skin_load","url":"{url}"}}"#))
            } else {
                skin_page(7, 1)
            }
        });
        let result = server.client().upload(png()).await.unwrap();
        assert_eq!((result.id, result.mine), (7, mine));
        let body = server.body_of("POST /api/legacy/skins");
        assert!(
            body.contains(r#"name="file"; filename="skin.png""#),
            "{body}"
        );
        assert!(body.contains("image/png"));
    }
}

#[tokio::test]
async fn upload_errors_with_http_200_and_local_checks() {
    let server = Server::start(|_| ok(r#"{"text":"Wrong size","error":"error"}"#));
    let error = server.client().upload(png()).await.unwrap_err();
    assert!(matches!(error, ElySkinsError::Api(m) if m == "Wrong size"));
    assert!(server.client().upload(b"text".to_vec()).await.is_err());
    assert_eq!(server.lines().len(), 1, "invalid files are not sent");
}

#[tokio::test]
async fn edit_keeps_unspecified_values() {
    let server = Server::start(|line| match line {
        "GET /skins" => user_page(1, 0),
        "PUT /api/legacy/skins/7" => ok(r#"{"text":"","error":"success_skin_edit"}"#),
        _ => skin_page(7, 1),
    });
    let edit = SkinEdit {
        name: Some("New name".into()),
        ..SkinEdit::default()
    };
    server.client().edit(7, &edit).await.unwrap();
    assert_eq!(
        server.body_of("PUT /api/legacy/skins/7"),
        "name=New+name&description=&kind=8&color=3c8c78&tags=a%2Cb&isSlim=1"
    );

    let too_many = SkinEdit {
        tags: Some(vec!["t".into(); 6]),
        ..SkinEdit::default()
    };
    for edit in [too_many, SkinEdit::default()] {
        let error = server.client().prepare_edit(7, &edit).await.unwrap_err();
        assert!(matches!(error, ElySkinsError::InvalidArgument(_)));
    }
}

#[tokio::test]
async fn editing_a_foreign_skin_is_refused() {
    let server = Server::start(|line| match line {
        "GET /skins" => user_page(1, 0),
        "GET /skins/s7/edit" => (302, "Location: /skins/s7\r\n".into(), Vec::new()),
        _ => skin_page(7, 2),
    });
    let edit = SkinEdit {
        slim: Some(false),
        ..SkinEdit::default()
    };
    let error = server.client().edit(7, &edit).await.unwrap_err();
    assert!(matches!(error, ElySkinsError::NotOwner(7)));
    assert!(server.lines().iter().all(|l| l.starts_with("GET")));
}

#[tokio::test]
async fn delete_checks_owner_and_worn_skin() {
    let server = Server::start(|line| match line {
        "GET /skins" => user_page(1, 7),
        "GET /skins/s7" => skin_page(7, 1),
        "GET /skins/s8" => skin_page(8, 2),
        "GET /skins/s9" => skin_page(9, 1),
        _ => ok(r#"{"error":"success_skin_delete"}"#),
    });
    let client = server.client();
    assert!(matches!(
        client.delete(7).await,
        Err(ElySkinsError::InvalidArgument(_))
    ));
    assert!(matches!(
        client.delete(8).await,
        Err(ElySkinsError::NotOwner(8))
    ));
    assert!(server.lines().iter().all(|l| l.starts_with("GET")));
    assert_eq!(client.delete(9).await.unwrap().id, 9);
    assert_eq!(server.lines().last().unwrap(), "DELETE /api/legacy/skins/9");
}

#[tokio::test]
async fn apply_and_takeoff_verify_the_result() {
    let worn = Arc::new(Mutex::new(3));
    let state = Arc::clone(&worn);
    let server = Server::start(move |line| {
        if line.starts_with("PUT") {
            let mut worn = state.lock().unwrap();
            *worn = if *worn == 3 { 7 } else { 0 };
            ok(r#"{"text":"","error":"success_skin_change"}"#)
        } else {
            user_page(1, *state.lock().unwrap())
        }
    });
    let client = server.client();
    assert!(client.apply(0).await.is_err());
    let result = client.apply(7).await.unwrap();
    assert_eq!((result.previous, result.current), (Some(3), Some(7)));
    assert_eq!(server.body_of("PUT /api/legacy/users/skin"), "skinId=7");
    let result = client.takeoff().await.unwrap();
    assert_eq!((result.previous, result.current), (Some(7), None));
    // The server now ignores the change, which must not look like success.
    assert!(client.apply(9).await.is_err());
}

#[test]
fn session_file_and_source_priority() {
    let home = TempDir::new("ely_session");
    let _guard = HomeGuard::new(home.path());
    let saved_env = std::env::var_os(ELY_COOKIE_ENV);
    let dir = Some(home.path());
    let key = |s: &str| ElySession::parse(s).unwrap();

    unsafe { std::env::remove_var(ELY_COOKIE_ENV) };
    assert!(matches!(
        resolve_session(None, dir),
        Err(ElySkinsError::NotAuthenticated(_))
    ));
    let path = save_session_at(dir, &key("saved")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert_eq!(resolve_session(None, dir).unwrap(), key("saved"));
    unsafe { std::env::set_var(ELY_COOKIE_ENV, "identity=env") };
    assert_eq!(resolve_session(None, dir).unwrap(), key("env"));
    assert_eq!(resolve_session(Some("flag"), dir).unwrap(), key("flag"));
    unsafe { std::env::set_var(ELY_COOKIE_ENV, "") };
    assert_eq!(resolve_session(None, dir).unwrap(), key("saved"));

    match saved_env {
        Some(value) => unsafe { std::env::set_var(ELY_COOKIE_ENV, value) },
        None => unsafe { std::env::remove_var(ELY_COOKIE_ENV) },
    }
    assert!(delete_session_at(dir).unwrap());
    assert!(!delete_session_at(dir).unwrap());
    assert!(!path.exists());
}

fn firefox_profile(dir: &Path, rows: &[(&str, &str, &str, i64)]) {
    std::fs::create_dir_all(dir).unwrap();
    let db = Connection::open(dir.join("cookies.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE moz_cookies (name TEXT, host TEXT, value TEXT,
         originAttributes TEXT, lastAccessed INTEGER)",
    )
    .unwrap();
    for (host, value, origin, time) in rows {
        db.execute(
            "INSERT INTO moz_cookies VALUES ('identity', ?1, ?2, ?3, ?4)",
            (host, value, origin, time),
        )
        .unwrap();
    }
}

#[tokio::test]
async fn firefox_import_uses_only_the_ely_cookie() {
    let dir = TempDir::new("ely_firefox");
    let profile = dir.join("p");
    firefox_profile(
        &profile,
        &[
            ("ely.by", "right", "", 1),
            ("evil.by", "wrong", "", 9),
            ("ely.by", "container", "^userContextId=1", 9),
        ],
    );
    let found = import_session(Browser::Firefox, Some(&profile))
        .await
        .unwrap();
    assert_eq!(found.session, ElySession::parse("right").unwrap());
    let json = serde_json::to_string(&found).unwrap();
    assert!(!json.contains("right"), "{json}");
    assert!(import_session(Browser::Auto, Some(&profile)).await.is_err());

    let empty = dir.join("empty");
    firefox_profile(&empty, &[]);
    assert!(import_session(Browser::Floorp, Some(&empty)).await.is_err());
}

#[test]
#[cfg(target_os = "linux")]
fn auto_import_takes_the_most_recent_profile() {
    let home = TempDir::new("ely_auto");
    let _guard = HomeGuard::new(home.path());
    firefox_profile(
        &home.join(".mozilla/firefox/a"),
        &[("ely.by", "older", "", 1)],
    );
    firefox_profile(
        &home.join(".config/floorp/b"),
        &[(".ely.by", "newer", "", 2)],
    );
    let found = tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(import_session(Browser::Auto, None))
        .unwrap();
    assert_eq!(found.browser, Browser::Floorp);
    assert_eq!(found.session, ElySession::parse("newer").unwrap());
}

/// Encrypted like Chrome does on Linux without a keyring: `v10`, database version 24.
#[cfg(target_os = "linux")]
const V10_COOKIE: &str = "76313051245edfa89f85e3e9f2730b49cea49455d5a2f1df4b4d9821fc6d48ae9b98aa045c2528bef0c8d6a075a0f7222b9000";

#[tokio::test]
#[cfg(target_os = "linux")]
async fn chrome_import_decrypts_and_reports_unknown_formats() {
    let encrypted: Vec<u8> = (0..V10_COOKIE.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&V10_COOKIE[i..i + 2], 16).unwrap())
        .collect();
    let dir = TempDir::new("ely_chrome");
    for (name, value, expected) in [
        ("good", encrypted.as_slice(), true),
        ("bad", b"v10 damaged data".as_slice(), false),
        ("new", b"v20 something".as_slice(), false),
    ] {
        let profile = dir.join(name);
        std::fs::create_dir_all(profile.join("Network")).unwrap();
        let db = Connection::open(profile.join("Network/Cookies")).unwrap();
        db.execute_batch(
            "CREATE TABLE meta (key TEXT, value TEXT);
             INSERT INTO meta VALUES ('version', '24');
             CREATE TABLE cookies (name TEXT, host_key TEXT, value TEXT,
             encrypted_value BLOB, last_access_utc INTEGER)",
        )
        .unwrap();
        db.execute(
            "INSERT INTO cookies VALUES ('identity', 'ely.by', '', ?1, 1)",
            [value],
        )
        .unwrap();
        let found = import_session(Browser::Chrome, Some(&profile)).await;
        if expected {
            let session = found.unwrap().session;
            assert_eq!(session, ElySession::parse("chrome-key").unwrap());
        } else {
            let error = found.unwrap_err().to_string();
            assert!(error.contains("provide it directly"), "{error}");
        }
    }
}
