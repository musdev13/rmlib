use std::path::Path;
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::{Value, json};

use super::presence::{Pace, Presence};
use super::{Activity, Button, Picture, discord_is_open};

#[path = "../../../tests/common/discord.rs"]
mod fake;

use fake::{CLOSE, Discord, Event, FRAME, HANDSHAKE, Manner, frame, place};

const PACE: Pace = Pace {
    pause: Duration::from_millis(150),
    check: Duration::from_millis(100),
};

/// Never without a place: that would be the Discord of whoever runs the tests.
fn presence(place: &Path) -> Presence {
    Presence::start(42, Some(place.to_path_buf()), PACE)
}

fn playing(state: &str) -> Option<Activity> {
    Some(Activity::new("Fun", state))
}

fn until(done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn payload(details: &str, state: &str) -> Value {
    serde_json::to_value(Activity::new(details, state).payload()).unwrap()
}

#[test]
fn lines_are_brought_to_what_discord_takes() {
    let details = |text: &str| payload(text, "")["details"].clone();
    for (text, expected) in [
        ("Fabulously Optimized", json!("Fabulously Optimized")),
        ("  two \n\t lines\u{0}\u{7} ", json!("two lines")),
        ("\u{202e}sdrawkcab\u{2066}", json!("sdrawkcab")),
        ("X", json!("\"X\"")),
        ("Я", json!("\"Я\"")),
        ("XY", json!("XY")),
        ("", Value::Null),
        (" \n\u{200e}", Value::Null),
    ] {
        assert_eq!(details(text), expected, "{text:?}");
    }
    assert_eq!(details(&"a".repeat(128)), json!("a".repeat(128)));
    let long = details(&"a".repeat(129));
    assert_eq!(long, json!(format!("{}…", "a".repeat(127))));
    let long = details(&"🎮".repeat(100));
    assert_eq!(long, json!(format!("{}…", "🎮".repeat(63))));
}

#[test]
fn what_is_absent_is_left_out() {
    assert_eq!(payload("", ""), json!({}));
    let mut activity = Activity::new("Fun", "Singleplayer");
    activity.since = Some(UNIX_EPOCH + Duration::from_millis(1_700_000_000_900));
    assert_eq!(
        serde_json::to_value(activity.payload()).unwrap(),
        json!({
            "details": "Fun",
            "state": "Singleplayer",
            "timestamps": {"start": 1_700_000_000},
        })
    );
}

#[test]
fn pictures_and_buttons_discord_would_refuse_are_left_out() {
    let mut activity = Activity::new("Fun", "");
    activity.large = Some(Picture::new("https://example.org/a b.png", "\nA cover\n"));
    activity.small = Some(Picture::new("neo_forge-2", ""));
    activity.buttons = vec![
        Button::new("Nothing", "example.org"),
        Button::new("x".repeat(33), "https://пример.example/ю?a=\"<b>"),
        Button::new("Two", "https://example.org/#play.example.org:25565"),
        Button::new("Three", "https://example.org"),
    ];
    assert_eq!(
        serde_json::to_value(activity.payload()).unwrap(),
        json!({
            "details": "Fun",
            "assets": {
                "large_image": "https://example.org/a%20b.png",
                "large_text": "A cover",
                "small_image": "neo_forge-2",
            },
            "buttons": [
                {
                    "label": format!("{}…", "x".repeat(31)),
                    "url": "https://xn--e1afmkfd.example/%D1%8E?a=%22%3Cb%3E",
                },
                {"label": "Two", "url": "https://example.org/#play.example.org:25565"},
            ],
        })
    );

    let long = |length: usize| format!("https://example.org/{}", "a".repeat(length - 20));
    for (image, valid) in [
        (long(256).as_str(), true),
        (&long(257), false),
        ("fabric", true),
        ("", false),
        ("a.png", false),
        ("C:\\a.png", false),
        ("http://example.org/a.png", false),
        ("https://", false),
        ("https://user:password@example.org/a.png", false),
        ("javascript:alert(1)", false),
    ] {
        assert_eq!(Picture::new(image, "").is_valid(), valid, "{image}");
    }
    for (label, url, valid) in [
        ("Open", long(512), true),
        ("Open", long(513), false),
        ("\n", long(30), false),
        ("Open", "file:///etc/passwd".into(), false),
    ] {
        assert_eq!(Button::new(label, &url).is_valid(), valid, "{url}");
    }
    let mut activity = Activity::new("Fun", "");
    activity.large = Some(Picture::new("a.png", "A"));
    activity.buttons = vec![Button::new("Nothing", "")];
    let shown = serde_json::to_value(activity.payload()).unwrap();
    assert_eq!(shown, json!({"details": "Fun"}));
}

#[test]
fn an_activity_is_shown_and_taken_away() {
    let place = place();
    let discord = Discord::open(&place, Manner::Answers);
    let presence = presence(&place);
    assert!(discord.quiet(Duration::from_millis(200)), "nothing to show");
    presence.set(playing("Singleplayer"));
    assert_eq!(discord.next(), Event::Connected);
    let greeting = json!({"v": 1, "client_id": "42"});
    assert_eq!(discord.next(), Event::Got(HANDSHAKE, greeting));
    let Event::Got(FRAME, data) = discord.next() else {
        panic!("no activity");
    };
    assert_eq!(data["args"]["pid"], std::process::id());
    let shown = json!({"details": "Fun", "state": "Singleplayer"});
    assert_eq!(data["args"]["activity"], shown);

    until(|| presence.is_shown());

    presence.set(None);
    assert!(!presence.is_shown());
    assert_eq!(discord.activity(), Value::Null);
    assert_eq!(discord.next(), Event::Closed);
    presence.set(playing("Multiplayer"));
    assert_eq!(discord.activity()["state"], "Multiplayer");
    presence.close(Duration::from_secs(10));
    assert_eq!(discord.activity(), Value::Null);
    assert_eq!(discord.next(), Event::Closed);
}

#[test]
fn only_the_last_of_many_updates_is_sent_and_not_at_once() {
    let place = place();
    let discord = Discord::open(&place, Manner::Answers);
    let presence = presence(&place);
    presence.set(playing("0"));
    assert_eq!(discord.activity()["state"], "\"0\"");
    let start = Instant::now();
    for number in 10..60 {
        presence.set(playing(&number.to_string()));
    }
    assert_eq!(discord.activity()["state"], "59");
    // Less than the pause by the time the first update was under way
    assert!(start.elapsed() > PACE.pause / 2, "{:?}", start.elapsed());
    assert!(discord.quiet(PACE.pause * 3));
}

#[test]
fn discord_may_be_opened_later_and_again() {
    let place = place();
    let presence = presence(&place);
    presence.set(playing("Singleplayer"));
    std::thread::sleep(PACE.pause * 2);
    for state in ["Singleplayer", "Multiplayer", "Multiplayer"] {
        presence.set(playing(state));
        let discord = Discord::open(&place, Manner::Answers);
        assert_eq!(discord.activity()["state"], state);
        assert!(discord.quiet(PACE.pause * 3), "sent once");
    }
    presence.set(playing("Singleplayer"));
    let start = Instant::now();
    presence.close(Duration::from_secs(20));
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn the_time_goes_on_through_every_state_and_a_restart_of_discord() {
    let since = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let place = place();
    let presence = presence(&place);
    for states in [["Installing", "Loading"], ["Singleplayer", "Multiplayer"]] {
        let discord = Discord::open(&place, Manner::Answers);
        for state in states {
            let mut activity = Activity::new("Fun", state);
            activity.since = Some(since);
            presence.set(Some(activity));
            // What was shown before comes first if Discord was closed meanwhile
            let shown = std::iter::repeat_with(|| discord.activity())
                .take(3)
                .inspect(|shown| assert_eq!(shown["timestamps"]["start"], 1_700_000_000))
                .find(|shown| shown["state"] == state);
            assert!(shown.is_some(), "{state}");
        }
        drop(discord);
        until(|| !presence.is_shown());
    }
}

#[test]
fn an_open_discord_is_seen_without_a_connection() {
    let place = place();
    assert!(!discord_is_open(Some(&place)));
    let discord = Discord::open(&place, Manner::Answers);
    assert!(discord_is_open(Some(&place)));
    assert!(discord.quiet(Duration::from_millis(100)));
    drop(discord);
    assert!(!discord_is_open(Some(&place)));
}

#[cfg(windows)]
#[test]
fn a_program_is_known_as_ours_also_through_another() {
    use super::attention::started_by;

    let us = std::process::id();
    let mut child = std::process::Command::new("cmd")
        .args(["/c", "ping -n 30 127.0.0.1 >nul"])
        .spawn()
        .unwrap();
    assert_eq!(started_by(child.id(), us), Some(true));
    assert_eq!(started_by(us, child.id()), Some(false));
    assert_eq!(started_by(us, us), Some(false));
    assert_eq!(started_by(u32::MAX, us), None);
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(super::idle().is_some());
}

#[test]
fn a_discord_that_hangs_holds_nothing_up() {
    let place = place();
    let discord = Discord::open(&place, Manner::Hangs);
    let presence = presence(&place);
    presence.set(playing("Singleplayer"));
    assert_eq!(discord.next(), Event::Connected);
    let start = Instant::now();
    presence.set(playing("Multiplayer"));
    assert!(start.elapsed() < Duration::from_millis(100));
    presence.close(Duration::from_millis(300));
    let waited = start.elapsed();
    assert!(waited >= Duration::from_millis(300), "{waited:?}");
    assert!(waited < Duration::from_secs(3), "{waited:?}");
}

#[test]
fn the_last_state_is_shown_once_discord_no_longer_hangs() {
    let place = place();
    let discord = Discord::open(&place, Manner::Hangs);
    let presence = presence(&place);
    presence.set(playing("Singleplayer"));
    assert_eq!(discord.next(), Event::Connected);
    presence.set(playing("Multiplayer"));
    drop(discord);
    let discord = Discord::open(&place, Manner::Answers);
    assert_eq!(discord.activity()["state"], "Multiplayer");
}

#[test]
fn garbage_is_no_connection() {
    let closed = json!({"code": 1000, "message": "bye"});
    for garbage in [
        vec![],
        vec![1, 0],
        vec![0xff; 4096],
        [1u32.to_le_bytes(), u32::MAX.to_le_bytes()].concat(),
        [FRAME.to_le_bytes(), 4u32.to_le_bytes(), *b"}{\xff\0"].concat(),
        frame(CLOSE, &closed),
    ] {
        let place = place();
        let presence = presence(&place);
        presence.set(playing("Singleplayer"));
        let discord = Discord::open(&place, Manner::Leaves(garbage.clone()));
        assert_eq!(discord.next(), Event::Connected);
        assert_eq!(discord.next(), Event::Closed);
        assert_eq!(discord.next(), Event::Connected, "tried again");
        drop(discord);
        let discord = Discord::open(&place, Manner::Answers);
        assert_eq!(discord.activity()["state"], "Singleplayer");
        assert_eq!(presence.refusal(), None);
    }
}

#[test]
fn garbage_after_the_greeting_does_no_harm() {
    let place = place();
    let mut bytes = frame(FRAME, &json!({"evt": "READY"}));
    bytes.extend([0xff; 4096]);
    let discord = Discord::open(&place, Manner::Says(bytes));
    let presence = presence(&place);
    presence.set(playing("Singleplayer"));
    assert_eq!(discord.activity()["state"], "Singleplayer");
    presence.set(playing("Multiplayer"));
    assert_eq!(discord.activity()["state"], "Multiplayer");
}

#[test]
fn an_unknown_application_is_not_asked_about_again() {
    for (message, reason) in [
        ("No such thing", "No such thing"),
        ("", "Invalid Client ID"),
    ] {
        let place = place();
        let refusal = frame(CLOSE, &json!({"code": 4000, "message": message}));
        let discord = Discord::open(&place, Manner::Leaves(refusal));
        let presence = presence(&place);
        presence.set(playing("Singleplayer"));
        assert_eq!(discord.next(), Event::Connected);
        assert_eq!(discord.next(), Event::Closed);
        presence.set(playing("Multiplayer"));
        assert!(discord.quiet(PACE.pause * 3));
        assert_eq!(presence.refusal().as_deref(), Some(reason));
        presence.close(Duration::from_secs(10));
    }
}

#[cfg(windows)]
#[test]
fn a_file_in_the_place_of_a_pipe_is_left_alone() {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), "mine").unwrap();
    let presence = presence(file.path());
    presence.set(playing("Singleplayer"));
    std::thread::sleep(PACE.pause * 2);
    presence.close(Duration::from_secs(10));
    assert_eq!(std::fs::read(file.path()).unwrap(), b"mine");
}
