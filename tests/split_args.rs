#![cfg(feature = "core")]

use rmlib::core::run::split_args;

fn check(input: &str, expected: &[&str]) {
    assert_eq!(split_args(input).unwrap(), expected, "{input:?}");
}

#[test]
fn splits_on_whitespace() {
    check("", &[]);
    check(" \t\n ", &[]);
    check("  -Xss2m\t-XX:+UseG1GC\n", &["-Xss2m", "-XX:+UseG1GC"]);
}

#[test]
fn quotes_group_and_join() {
    check(r#"-Dname="a b" 'c d'"#, &["-Dname=a b", "c d"]);
    check(r#"a"b c"'d e'f"#, &["ab cd ef"]);
    check(r#""it's" 'say "hi"'"#, &["it's", r#"say "hi""#]);
    check(r#""" '' a"#, &["", "", "a"]);
}

#[test]
fn backslash_escapes() {
    check(r#"\"a\" O\'Brien"#, &[r#""a""#, "O'Brien"]);
    check(r#""a \"b\"""#, &[r#"a "b""#]);
    check(r#""C:\dir\\" next"#, &[r"C:\dir\", "next"]);
    check(r#"a\\\"b"#, &[r#"a\"b"#]);
    check(r"'a\' b", &[r"a\", "b"]);
}

#[test]
fn windows_paths_are_unchanged() {
    check(r"C:\foo\bar -x", &[r"C:\foo\bar", "-x"]);
    check(r"\\server\share\f", &[r"\\server\share\f"]);
    check(r"C:\foo\", &[r"C:\foo\"]);
    check(
        r#"-Dp="C:\Program Files\x" 'D:\a b\'"#,
        &[r"-Dp=C:\Program Files\x", r"D:\a b\"],
    );
    check(r#""\\server\my share""#, &[r"\\server\my share"]);
}

#[test]
fn backslash_before_whitespace_is_literal() {
    check(r"C:\dir\ -x", &[r"C:\dir\", "-x"]);
    check(r"a\ b", &[r"a\", "b"]);
    check(r"C:\dir\\ next", &[r"C:\dir\\", "next"]);
}

#[test]
fn without_quotes_splits_like_whitespace() {
    for input in [
        r"C:\dir\ -x",
        r"\\server\share\ \ a\\ b",
        "-Da=\\\t-Db\u{a0}c\\\nd",
        r"trailing\",
    ] {
        let expected: Vec<&str> = input.split_whitespace().collect();
        check(input, &expected);
    }
}

#[test]
fn unbalanced_quotes_are_errors() {
    for input in [r#""a"#, r#"a ""#, r#""C:\dir\""#] {
        assert_eq!(split_args(input).unwrap_err(), "unterminated double quote");
    }
    for input in ["'a", "O'Brien"] {
        assert_eq!(split_args(input).unwrap_err(), "unterminated single quote");
    }
}
