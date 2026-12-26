#![cfg(feature = "resman-servers")]

mod common;

use std::fs;

use common::TempDir;
use rmlib::extra::resman::servers::{ServerError, Servers};

fn string(out: &mut Vec<u8>, text: &[u8]) {
    out.extend((text.len() as u16).to_be_bytes());
    out.extend(text);
}

fn tag(out: &mut Vec<u8>, id: u8, name: &str, payload: &[u8]) {
    out.push(id);
    string(out, name.as_bytes());
    out.extend(payload);
}

fn text(out: &mut Vec<u8>, name: &str, value: &[u8]) {
    out.push(8);
    string(out, name.as_bytes());
    string(out, value);
}

/// A compound of a server, without its end.
fn server(name: &[u8], address: &str, hidden: u8) -> Vec<u8> {
    let mut out = Vec::new();
    text(&mut out, "name", name);
    text(&mut out, "ip", address.as_bytes());
    tag(&mut out, 1, "hidden", &[hidden]);
    out
}

/// A file with these servers, and a tag of every type around them.
fn file(servers: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![10, 0, 0];
    for (id, size) in [(1, 1), (2, 2), (3, 4), (4, 8), (5, 4), (6, 8)] {
        tag(&mut out, id, &format!("n{id}"), &vec![0xff; size]);
    }
    tag(&mut out, 7, "bytes", &[0, 0, 0, 2, 1, 2]);
    tag(&mut out, 11, "ints", &[0, 0, 0, 1, 1, 2, 3, 4]);
    tag(&mut out, 12, "longs", &[0, 0, 0, 1, 1, 2, 3, 4, 5, 6, 7, 8]);
    tag(&mut out, 9, "empty", &[3, 0, 0, 0, 0]);
    // NUL and a character beyond the BMP in modified UTF-8
    text(&mut out, "odd", b"\xc0\x80\xed\xa0\xbd\xed\xb8\x80");
    let mut list = vec![10];
    list.extend((servers.len() as i32).to_be_bytes());
    for server in servers {
        list.extend(server);
        list.push(0);
    }
    tag(&mut out, 9, "servers", &list);
    out.push(0);
    out
}

fn first() -> Vec<u8> {
    let mut first = server(b"caf\xc3\xa9 \xed\xa0\xbd\xed\xb8\x80", "a.example", 0);
    tag(&mut first, 1, "acceptTextures", &[1]);
    let mut nested = Vec::new();
    text(&mut nested, "x", b"y");
    nested.push(0);
    tag(&mut first, 10, "modded", &nested);
    first
}

#[test]
fn what_is_not_understood_survives_a_rewrite() {
    let tmp = TempDir::new("servers");
    let hidden = server(b"recent", "b.example:1", 1);
    let before = file(&[first(), hidden.clone()]);
    tmp.write("servers.dat", &before);
    let servers = Servers::at(tmp.path());

    let list = servers.list().unwrap();
    assert_eq!(list[0].name, "café 😀");
    assert!(!list[0].hidden && list[1].hidden);

    let added = servers.add("new 😀", "[::1]:25566").unwrap();
    assert_eq!(added.index, 3);
    let new = server(b"new \xed\xa0\xbd\xed\xb8\x80", "[::1]:25566", 0);
    let after = fs::read(servers.path()).unwrap();
    assert_eq!(after, file(&[first(), hidden, new]));

    servers.remove("new 😀").unwrap();
    assert_eq!(fs::read(servers.path()).unwrap(), before);
}

#[test]
fn a_missing_file_is_empty_and_add_makes_it() {
    let tmp = TempDir::new("servers");
    let servers = Servers::at(tmp.join("game"));
    assert!(servers.list().unwrap().is_empty());
    assert!(!servers.path().exists());
    servers.add("one", "example.org").unwrap();
    assert_eq!(servers.list().unwrap()[0].address, "example.org");
}

#[test]
fn bad_names_and_addresses_are_refused() {
    let tmp = TempDir::new("servers");
    let servers = Servers::at(tmp.path());
    for address in ["", "a b", "a\n", "host:", "host:0", "host:70000", "[::1]x"] {
        assert!(
            matches!(
                servers.add("x", address),
                Err(ServerError::InvalidAddress(_))
            ),
            "{address:?}"
        );
    }
    assert!(matches!(
        servers.add(" ", "host"),
        Err(ServerError::InvalidName(_))
    ));
    assert!(!servers.path().exists());
}

#[test]
fn removing_is_never_ambiguous() {
    let tmp = TempDir::new("servers");
    let servers = Servers::at(tmp.path());
    servers.add("same", "a").unwrap();
    servers.add("same", "b").unwrap();
    assert!(matches!(
        servers.remove("same"),
        Err(ServerError::Ambiguous { matches, .. }) if matches.len() == 2
    ));
    assert!(matches!(servers.remove("3"), Err(ServerError::NotFound(_))));
    assert!(matches!(
        servers.remove_at(1, "same", "b"),
        Err(ServerError::Changed(1))
    ));
    assert_eq!(servers.remove_at(2, "same", "b").unwrap().address, "b");
    assert_eq!(servers.remove("1").unwrap().address, "a");
    assert!(servers.list().unwrap().is_empty());
}

#[test]
fn damaged_files_are_errors_and_stay() {
    let tmp = TempDir::new("servers");
    let servers = Servers::at(tmp.path());
    let good = file(&[first()]);
    let mut bad: Vec<Vec<u8>> = (0..good.len()).map(|n| good[..n].to_vec()).collect();
    // Compressed, trailing data, huge lengths, a list of nothing, deep nesting
    bad.push(vec![0x1f, 0x8b, 8, 0]);
    bad.push([good.clone(), vec![0]].concat());
    bad.push(vec![10, 0, 0, 7, 0, 0, 0x7f, 0xff, 0xff, 0xff]);
    bad.push(vec![10, 0, 0, 9, 0, 0, 10, 0x7f, 0xff, 0xff, 0xff]);
    bad.push(vec![10, 0, 0, 9, 0, 0, 0, 0x7f, 0xff, 0xff, 0xff, 0]);
    bad.push([vec![10, 0, 0], [10, 0, 0].repeat(100_000)].concat());
    bad.push([vec![10, 0, 0, 9, 0, 0], [9, 0, 0, 0, 1].repeat(100_000)].concat());
    let mut wrong = vec![10, 0, 0];
    text(&mut wrong, "servers", b"no");
    wrong.push(0);
    bad.push(wrong);
    for bytes in bad {
        tmp.write("servers.dat", &bytes);
        assert!(matches!(servers.list(), Err(ServerError::Corrupt { .. })));
        assert!(matches!(
            servers.add("x", "host"),
            Err(ServerError::Corrupt { .. })
        ));
        assert_eq!(fs::read(servers.path()).unwrap(), bytes);
    }
}

#[cfg(feature = "instances")]
#[test]
fn nothing_changes_while_a_session_is_held() {
    let tmp = TempDir::new("servers");
    let lock = tmp.write("rml-playtime/sessions/1.lock", b"");
    let servers = Servers::at(tmp.path());
    let held = fs::File::options().write(true).open(&lock).unwrap();
    held.lock().unwrap();
    assert!(matches!(
        servers.add("x", "host"),
        Err(ServerError::Running(_))
    ));
    drop(held);
    servers.add("x", "host").unwrap();
}
