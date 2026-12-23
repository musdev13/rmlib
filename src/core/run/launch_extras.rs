//! Launch settings beyond [`LaunchOptions`](super::LaunchOptions): quick play,
//! window size and the other features that version JSON rules can ask for.

use std::fmt;
use std::str::FromStr;

use serde_json::Value;

use super::load_version_data::VersionData;

const DEFAULT_PORT: u16 = 25565;

/// A multiplayer server, written as `host`, `host:port` or `[v6]:port`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerAddress {
    pub host: String,
    pub port: Option<u16>,
}

impl FromStr for ServerAddress {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let invalid = || format!("invalid server address: {text:?} (expected HOST[:PORT])");
        let (host, port) = if let Some(rest) = text.strip_prefix('[') {
            let (host, tail) = rest.split_once(']').ok_or_else(invalid)?;
            match tail {
                "" => (host, None),
                _ => (host, Some(tail.strip_prefix(':').ok_or_else(invalid)?)),
            }
        } else if text.matches(':').count() == 1 {
            let (host, port) = text.split_once(':').ok_or_else(invalid)?;
            (host, Some(port))
        } else {
            // No port, or a bare IPv6 address
            (text, None)
        };
        let port = port
            .map(|p| {
                p.parse::<u16>()
                    .ok()
                    .filter(|p| *p != 0)
                    .ok_or_else(invalid)
            })
            .transpose()?;
        if host.is_empty()
            || host.starts_with('-')
            || host.contains(|c: char| c.is_whitespace() || c.is_control())
            || host.contains(['/', '$', '[', ']'])
        {
            return Err(invalid());
        }
        Ok(Self {
            host: host.to_string(),
            port,
        })
    }
}

impl fmt::Display for ServerAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.port {
            Some(port) if self.host.contains(':') => write!(f, "[{}]:{port}", self.host),
            Some(port) => write!(f, "{}:{port}", self.host),
            None => f.write_str(&self.host),
        }
    }
}

/// What the game joins right after it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickPlay {
    Multiplayer(ServerAddress),
    /// Directory name of a world under `saves`. Needs Minecraft 1.20 or newer.
    Singleplayer(String),
}

/// Initial window size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LaunchExtras {
    pub quick_play: Option<QuickPlay>,
    pub resolution: Option<Resolution>,
    /// Start the demo mode (`is_demo_user`).
    pub demo: bool,
    /// File where the game records the quick play session (`has_quick_plays_support`).
    /// Ignored by versions that do not support it.
    pub quick_play_log: Option<String>,
}

/// What [`LaunchExtras`] mean for one version.
#[derive(Default)]
pub(crate) struct Resolved {
    pub features: Vec<&'static str>,
    pub placeholders: Vec<(&'static str, String)>,
    /// Arguments for versions whose JSON has no rule for the request.
    pub game_args: Vec<String>,
}

fn declares(data: &VersionData, feature: &str) -> bool {
    [Some(&data.version_json), data.modloader_json.as_ref()]
        .into_iter()
        .flatten()
        .filter_map(|json| json["arguments"]["game"].as_array())
        .flatten()
        .filter_map(|argument| argument["rules"].as_array())
        .flatten()
        .any(|rule| rule["features"].get(feature).and_then(Value::as_bool) == Some(true))
}

impl LaunchExtras {
    pub(crate) fn resolve(&self, data: &VersionData) -> Result<Resolved, String> {
        let mut out = Resolved::default();
        if let Some(Resolution { width, height }) = self.resolution {
            if width == 0 || height == 0 {
                return Err("window width and height must be above zero".into());
            }
            if declares(data, "has_custom_resolution") {
                out.features.push("has_custom_resolution");
                out.placeholders
                    .push(("resolution_width", width.to_string()));
                out.placeholders
                    .push(("resolution_height", height.to_string()));
            } else {
                out.game_args.extend([
                    "--width".into(),
                    width.to_string(),
                    "--height".into(),
                    height.to_string(),
                ]);
            }
        }
        match &self.quick_play {
            Some(QuickPlay::Multiplayer(server)) => {
                // The fields are public: check them again
                server.to_string().parse::<ServerAddress>()?;
                if declares(data, "is_quick_play_multiplayer") {
                    out.features.push("is_quick_play_multiplayer");
                    out.placeholders
                        .push(("quickPlayMultiplayer", server.to_string()));
                } else {
                    out.game_args.extend([
                        "--server".into(),
                        server.host.clone(),
                        "--port".into(),
                        server.port.unwrap_or(DEFAULT_PORT).to_string(),
                    ]);
                }
            }
            Some(QuickPlay::Singleplayer(world)) => {
                if !crate::core::safe_name(world) || world == ".." || world.contains("${") {
                    return Err(format!("invalid world name: {world:?}"));
                }
                if !declares(data, "is_quick_play_singleplayer") {
                    return Err(
                        "this version cannot open a world from the command line (needs 1.20 or newer)"
                            .into(),
                    );
                }
                out.features.push("is_quick_play_singleplayer");
                out.placeholders
                    .push(("quickPlaySingleplayer", world.clone()));
            }
            None => {}
        }
        if self.demo {
            if declares(data, "is_demo_user") {
                out.features.push("is_demo_user");
            } else {
                out.game_args.push("--demo".into());
            }
        }
        if let Some(path) = &self.quick_play_log
            && declares(data, "has_quick_plays_support")
        {
            out.features.push("has_quick_plays_support");
            out.placeholders.push(("quickPlayPath", path.clone()));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::ServerAddress;

    #[test]
    fn server_addresses() {
        for (text, host, port) in [
            ("example.org", "example.org", None),
            ("example.org:25570", "example.org", Some(25570)),
            ("::1", "::1", None),
            ("[::1]", "::1", None),
            ("[::1]:1", "::1", Some(1)),
        ] {
            let parsed: ServerAddress = text.parse().unwrap();
            assert_eq!((parsed.host.as_str(), parsed.port), (host, port), "{text}");
        }
        for text in [
            "", ":1", "a:0", "a:x", "a:70000", "a b", "-x", "a/b", "[::1", "[::1]x", "${x}",
        ] {
            assert!(text.parse::<ServerAddress>().is_err(), "{text}");
        }
    }
}
