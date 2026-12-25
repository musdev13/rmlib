//! `server.properties` and `eula.txt`: the format of `java.util.Properties`.
//!
//! What is not changed is written back byte for byte, with comments, order and
//! unknown keys.

use std::fmt;
use std::net::IpAddr;
use std::path::Path;
use std::str::FromStr;

use super::error::ServerError;

#[derive(Debug, Clone)]
struct Line {
    /// With its continuations and line ends.
    raw: String,
    /// `None` for comments and empty lines.
    pair: Option<(String, String)>,
}

/// An edited properties file. If a key is there twice the last one counts, as in Java.
#[derive(Debug, Clone, Default)]
pub struct Properties {
    lines: Vec<Line>,
    /// Old servers write ISO 8859-1, new ones UTF-8.
    latin1: bool,
}

/// Spaces between the parts of a line.
/// Whether the value of this property is a password or the like, which is not to
/// be shown.
pub fn is_secret_property(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key.contains("password") || key.contains("secret")
}

fn space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{c}')
}

/// Splits after every line end: `\n`, `\r\n` or `\r`.
fn natural_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    for at in 0..bytes.len() {
        if bytes[at] == b'\n' || (bytes[at] == b'\r' && bytes.get(at + 1) != Some(&b'\n')) {
            lines.push(&text[start..=at]);
            start = at + 1;
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

fn content(line: &str) -> &str {
    line.trim_end_matches(['\r', '\n'])
}

/// Whether the line goes on in the next one: it ends with an odd number of `\`.
fn continues(line: &str) -> bool {
    line.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1
}

fn unescape(text: &str) -> Result<String, String> {
    // `\u` names UTF-16 units: two of them may be one character
    let mut units: Vec<u16> = Vec::with_capacity(text.len());
    let mut chars = text.chars();
    let mut buffer = [0; 2];
    while let Some(c) = chars.next() {
        let c = if c == '\\' {
            match chars.next() {
                Some('t') => '\t',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('f') => '\u{c}',
                Some('u') => {
                    let digits: String = chars.by_ref().take(4).collect();
                    let unit = Some(&digits)
                        .filter(|d| d.len() == 4 && d.bytes().all(|b| b.is_ascii_hexdigit()))
                        .and_then(|d| u16::from_str_radix(d, 16).ok())
                        .ok_or_else(|| format!("invalid escape \\u{digits}"))?;
                    units.push(unit);
                    continue;
                }
                Some(c) => c,
                None => break,
            }
        } else {
            c
        };
        units.extend_from_slice(c.encode_utf16(&mut buffer));
    }
    Ok(String::from_utf16_lossy(&units))
}

/// As Java writes it: ASCII only, which every version reads the same.
fn escape(text: &str, key: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, c) in text.chars().enumerate() {
        match c {
            ' ' if key || at == 0 => out.push_str("\\ "),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{c}' => out.push_str("\\f"),
            '\\' | '=' | ':' | '#' | '!' => out.extend(['\\', c]),
            ' '..='~' => out.push(c),
            c => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
        }
    }
    out
}

/// The key and the value of a joined line.
fn split_pair(line: &str) -> (&str, &str) {
    let mut escaped = false;
    let end = line
        .char_indices()
        .find(|(_, c)| {
            let found = !escaped && (space(*c) || matches!(c, '=' | ':'));
            escaped = *c == '\\' && !escaped;
            found
        })
        .map_or(line.len(), |(at, _)| at);
    let rest = line[end..].trim_start_matches(space);
    let rest = rest.strip_prefix(['=', ':']).unwrap_or(rest);
    (&line[..end], rest.trim_start_matches(space))
}

impl Properties {
    /// What a new server starts with: only this computer can join it.
    pub fn new_server() -> Self {
        let mut properties = Self::default();
        properties.set_address(&Address::Localhost);
        properties.set("server-port", &DEFAULT_PORT.to_string());
        properties.set("online-mode", "true");
        // New versions turn it on by themselves, and then nobody can join
        properties.set("white-list", "false");
        properties
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let (text, latin1) = match std::str::from_utf8(bytes) {
            Ok(text) => (text.to_string(), false),
            Err(_) => (bytes.iter().map(|b| char::from(*b)).collect(), true),
        };
        let mut lines = Vec::new();
        let mut natural = natural_lines(&text).into_iter().enumerate();
        while let Some((number, line)) = natural.next() {
            let mut raw = line.to_string();
            let start = content(line).trim_start_matches(space);
            if start.is_empty() || start.starts_with(['#', '!']) {
                lines.push(Line { raw, pair: None });
                continue;
            }
            let mut joined = start.to_string();
            while continues(&joined) {
                joined.pop();
                let Some((_, next)) = natural.next() else {
                    break;
                };
                raw.push_str(next);
                joined.push_str(content(next).trim_start_matches(space));
            }
            let (key, value) = split_pair(&joined);
            let decode =
                |text: &str| unescape(text).map_err(|e| format!("line {}: {e}", number + 1));
            let pair = Some((decode(key)?, decode(value)?));
            lines.push(Line { raw, pair });
        }
        Ok(Self { lines, latin1 })
    }

    /// Reads a file; one that does not exist is empty.
    pub fn read(path: &Path) -> Result<Self, ServerError> {
        match std::fs::read(path) {
            Ok(bytes) => Self::parse(&bytes)
                .map_err(|e| ServerError::InvalidSettings(format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(ServerError::io(path)(e)),
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let text: String = self.lines.iter().map(|line| line.raw.as_str()).collect();
        if self.latin1 {
            // Everything is from such a file, or ASCII
            text.chars().map(|c| c as u8).collect()
        } else {
            text.into_bytes()
        }
    }

    /// Replaces the file at once, never in part.
    pub fn write(&self, path: &Path) -> Result<(), ServerError> {
        musutils::fs::write_atomic(path, self.to_bytes()).map_err(ServerError::io(path))
    }

    fn position(&self, key: &str) -> Option<usize> {
        self.lines
            .iter()
            .rposition(|line| line.pair.as_ref().is_some_and(|(k, _)| k == key))
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        let (_, value) = self.lines[self.position(key)?].pair.as_ref()?;
        Some(value)
    }

    /// Keys and values in the order of the file.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.lines
            .iter()
            .enumerate()
            .filter_map(|(at, line)| {
                let (key, value) = line.pair.as_ref()?;
                (self.position(key) == Some(at)).then_some((key, value))
            })
            .map(|(key, value)| (key.as_str(), value.as_str()))
    }

    /// Changes the value in its place, or adds the key at the end.
    pub fn set(&mut self, key: &str, value: &str) {
        if self.get(key) == Some(value) {
            return;
        }
        let end = |line: &Line| line.raw[content(&line.raw).len()..].to_string();
        let newline = self
            .lines
            .first()
            .map(end)
            .filter(|end| !end.is_empty())
            .unwrap_or_else(|| "\n".into());
        let line = Line {
            raw: format!("{}={}{newline}", escape(key, true), escape(value, false)),
            pair: Some((key.to_string(), value.to_string())),
        };
        if let Some(at) = self.position(key) {
            self.lines[at] = line;
            return;
        }
        if let Some(last) = self.lines.last_mut()
            && end(last).is_empty()
        {
            last.raw.push_str(&newline);
        }
        self.lines.push(line);
    }

    /// Whether the key was there. The server then takes its default.
    pub fn remove(&mut self, key: &str) -> bool {
        let before = self.lines.len();
        self.lines
            .retain(|line| line.pair.as_ref().is_none_or(|(k, _)| k != key));
        self.lines.len() < before
    }

    pub fn address(&self) -> Address {
        Address::of_property(self.get("server-ip").unwrap_or_default())
    }

    pub fn set_address(&mut self, address: &Address) {
        self.set("server-ip", address.property());
    }

    pub fn port(&self) -> Result<u16, ServerError> {
        let Some(port) = self.get("server-port") else {
            return Ok(DEFAULT_PORT);
        };
        port.trim()
            .parse()
            .ok()
            .filter(|port| *port > 0)
            .ok_or_else(|| {
                ServerError::InvalidSettings(format!(
                    "server-port is not a port from 1 to 65535: {port:?}"
                ))
            })
    }

    /// Whether players need a Minecraft account.
    pub fn online_mode(&self) -> bool {
        self.get("online-mode")
            .is_none_or(|value| value.trim().eq_ignore_ascii_case("true"))
    }

    /// Whether others than this computer can join under any name.
    pub fn open_to_anyone(&self) -> bool {
        !self.online_mode() && !self.address().is_local()
    }
}

const DEFAULT_PORT: u16 = 25565;

/// Where a server listens, `server-ip` in `server.properties`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Address {
    /// Only this computer: `localhost`.
    #[default]
    Localhost,
    /// Every network of this computer: `0.0.0.0`.
    All,
    /// One IP address or host name of this computer.
    Custom(String),
}

fn host_name(text: &str) -> bool {
    let label = |label: &str| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    };
    text.len() <= 253
        && text.split('.').all(label)
        // A mistyped IP address
        && !text.chars().all(|c| c.is_ascii_digit() || c == '.')
}

impl Address {
    /// An empty `server-ip` means every network.
    fn of_property(text: &str) -> Self {
        match text.trim() {
            "" => Address::All,
            text => text
                .parse()
                .unwrap_or_else(|_| Address::Custom(text.to_string())),
        }
    }

    /// The value of `server-ip`, also what to listen on.
    pub fn property(&self) -> &str {
        match self {
            Address::Localhost => "127.0.0.1",
            Address::All => "0.0.0.0",
            Address::Custom(address) => address,
        }
    }

    /// Whether only this computer can connect.
    pub fn is_local(&self) -> bool {
        match self {
            Address::Localhost => true,
            Address::All => false,
            Address::Custom(address) => address
                .parse::<IpAddr>()
                .is_ok_and(|address| address.is_loopback()),
        }
    }
}

impl FromStr for Address {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.eq_ignore_ascii_case("localhost") || text == "127.0.0.1" {
            Ok(Address::Localhost)
        } else if matches!(text, "0.0.0.0" | "::") {
            Ok(Address::All)
        } else if text.parse::<IpAddr>().is_ok() || host_name(text) {
            Ok(Address::Custom(text.to_string()))
        } else {
            Err("expected localhost, 0.0.0.0, or an IP address or host name without a port".into())
        }
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Address::Localhost => "localhost",
            Address::All => "0.0.0.0",
            Address::Custom(address) => address,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(properties: &Properties) -> String {
        String::from_utf8(properties.to_bytes()).unwrap()
    }

    #[test]
    fn what_is_not_changed_stays_as_it_was() {
        let file = "#Minecraft server properties\r\n! note\r\n\r\n  a : 1\r\nmotd=A \\\r\n    \
                    long \\u0416\\=\\:x\r\nmine\\ key=\r\nurl=http\\://x\r\nlast one";
        let mut p = Properties::parse(file.as_bytes()).unwrap();
        assert_eq!(text(&p), file);
        let all: Vec<_> = p.iter().collect();
        assert_eq!(
            all,
            [
                ("a", "1"),
                ("motd", "A long Ж=:x"),
                ("mine key", ""),
                ("url", "http://x"),
                ("last", "one"),
            ]
        );
        p.set("a", "1");
        p.set("last", "one");
        assert_eq!(text(&p), file);

        p.set("a", "2");
        p.set("new", " x=Ж😀\\");
        assert!(p.remove("url") && !p.remove("url"));
        let changed = text(&p);
        assert_eq!(
            changed,
            file.replace("  a : 1", "a=2")
                .replace("url=http\\://x\r\n", "")
                + "\r\nnew=\\ x\\=\\u0416\\uD83D\\uDE00\\\\\r\n"
        );
        let again = Properties::parse(changed.as_bytes()).unwrap();
        assert_eq!(again.get("new"), Some(" x=Ж😀\\"));
        assert_eq!(again.get("motd"), Some("A long Ж=:x"));
    }

    #[test]
    fn odd_files() {
        // Java takes the last one
        let mut p = Properties::parse(b"a=1\nb=2\na=3").unwrap();
        assert_eq!(p.get("a"), Some("3"));
        assert_eq!(p.iter().collect::<Vec<_>>(), [("b", "2"), ("a", "3")]);
        p.set("a", "4");
        assert_eq!(text(&p), "a=1\nb=2\na=4\n");
        assert!(p.remove("a"));
        assert_eq!(text(&p), "b=2\n");

        let latin = b"motd=caf\xe9\nx=1\n";
        let mut p = Properties::parse(latin).unwrap();
        assert_eq!(p.get("motd"), Some("café"));
        assert_eq!(p.to_bytes(), latin);
        p.set("x", "é");
        assert_eq!(p.to_bytes(), b"motd=caf\xe9\nx=\\u00E9\n");

        assert_eq!(
            Properties::parse(b"a=1\nb=\\u12").unwrap_err(),
            "line 2: invalid escape \\u12"
        );
        let p = Properties::parse(b"a=x\\").unwrap();
        assert_eq!(p.get("a"), Some("x"));
        assert_eq!(p.to_bytes(), b"a=x\\");
    }

    #[test]
    fn addresses() {
        for (given, stored, local) in [
            ("localhost", "127.0.0.1", true),
            ("127.0.0.1", "127.0.0.1", true),
            ("127.0.0.2", "127.0.0.2", true),
            ("::1", "::1", true),
            ("0.0.0.0", "0.0.0.0", false),
            ("192.168.1.5", "192.168.1.5", false),
            ("mc.example.org", "mc.example.org", false),
        ] {
            let address: Address = given.parse().unwrap();
            assert_eq!(address.property(), stored);
            assert_eq!(address.is_local(), local, "{given}");
            let mut p = Properties::new_server();
            p.set_address(&address);
            assert_eq!(p.address(), address);
            p.set("online-mode", "false");
            assert_eq!(p.open_to_anyone(), !local);
        }
        for bad in [
            "",
            " ",
            "1.2.3",
            "300.1.1.1",
            "a:25565",
            "a b",
            "-a",
            "a..b",
            "a\nb",
            "http://x",
        ] {
            assert!(bad.parse::<Address>().is_err(), "{bad:?}");
        }
        assert_eq!(Properties::default().address(), Address::All);
        let new = Properties::new_server();
        assert_eq!(new.address(), Address::Localhost);
        assert_eq!(new.port().unwrap(), 25565);
        assert!(new.online_mode());
        let mut p = Properties::default();
        for bad in ["0", "65536", "x", ""] {
            p.set("server-port", bad);
            assert!(p.port().is_err(), "{bad}");
        }
    }
}
