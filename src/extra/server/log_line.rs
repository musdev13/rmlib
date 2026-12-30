//! What the output of a server says about its state and players.
//!
//! Chat is logged too, but always after the name of its writer: `<Steve> text`,
//! `* Steve text`, `[Steve] text`. So a message counts only if the text of the log
//! entry starts with it, and with a plain player name where it names one.

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Event {
    /// The world is loaded and players can join.
    Ready,
    /// A player with the right to it can end the server too.
    Stopping,
    Crashed,
    /// With the name of the account, in every version since 1.2.5.
    LoggedIn(String),
    /// With the name as shown, which a team can decorate.
    Joined(String),
    Left(String),
    /// `save-all` is done.
    Saved,
    /// `save-off` turned saving off.
    SavingOff,
    /// `save-off` found it off already. Not every version says so.
    SavingWasOff,
}

fn is_time(word: &str) -> bool {
    let time = word.split('.').next().unwrap_or_default();
    let parts: Vec<&str> = time.split(':').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit()))
}

/// The text of a log entry, without the time, the thread and the level:
/// - `[12:00:00] [Server thread/INFO]: text` since 1.7,
/// - `2013-01-01 12:00:00 [INFO] text` before,
/// - `[12:00:00 INFO]: text` in servers made from Bukkit,
/// - `[12:00:00] [Server thread/INFO] [minecraft/MinecraftServer]: text` in NeoForge.
fn message(line: &str) -> Option<&str> {
    let line = line.trim_end();
    if !line.starts_with('[') {
        let (date, rest) = line.split_once(' ')?;
        let (time, rest) = rest.split_once(' ')?;
        let dated = date.len() == 10 && date.bytes().all(|b| b.is_ascii_digit() || b == b'-');
        let (_, text) = rest.strip_prefix('[')?.split_once("] ")?;
        // Forge for 1.6 adds the name of the logger
        let text = text.strip_prefix("[Minecraft-Server] ").unwrap_or(text);
        return (dated && is_time(time)).then_some(text);
    }
    let mut rest = line;
    let mut first = true;
    loop {
        let (group, after) = rest.strip_prefix('[')?.split_once(']')?;
        if first && !group.split(' ').any(is_time) {
            return None;
        }
        first = false;
        if let Some(text) = after.strip_prefix(": ") {
            return Some(text);
        }
        rest = after.strip_prefix(' ')?;
    }
}

/// Names of accounts have letters, digits and `_`; servers without accounts and
/// bridges to other editions allow a little more, but no spaces.
fn player(text: &str) -> Option<String> {
    let plain = |c: char| c.is_ascii_graphic() && !"<>[](){}:/*\"".contains(c);
    ((1..=16).contains(&text.len()) && text.chars().all(plain)).then(|| text.to_string())
}

pub(super) fn event(line: &str) -> Option<Event> {
    // Some old versions log the colors of the message
    let line = without_colors(line);
    let text = message(&line)?;
    // Since 26.x before all that the server itself tells the players. What players
    // say has their name after it as before.
    let text = text.strip_prefix("System chat: ").unwrap_or(text);
    // Before 1.3 the answers to commands start with who gave them
    let answer = text.strip_prefix("CONSOLE: ").unwrap_or(text);
    if matches!(
        answer,
        "Saved the game" | "Saved the world" | "Save complete."
    ) {
        return Some(Event::Saved);
    }
    if matches!(
        answer,
        "Automatic saving is now disabled" // since 1.13
            | "Turned off world auto-saving" // 1.6 to 1.12
            | "Disabled level saving.." // CraftBukkit and Paper 1.7.10
            | "Disabling level saving.." // 1.2.5
    ) {
        return Some(Event::SavingOff);
    }
    if answer.strip_suffix('.').unwrap_or(answer) == "Saving is already turned off" {
        return Some(Event::SavingWasOff);
    }
    if text.starts_with("Done (") {
        return Some(Event::Ready);
    }
    // The last is Beta's answer to `stop`
    if matches!(text, "Stopping server" | "Stopping the server")
        || answer == "Stopping the server.."
    {
        return Some(Event::Stopping);
    }
    if [
        "Encountered an unexpected exception",
        "Failed to start the minecraft server",
        "This crash report has been saved to",
    ]
    .iter()
    .any(|start| text.starts_with(start))
    {
        return Some(Event::Crashed);
    }
    if let Some((who, _)) = text.split_once(" logged in with entity id ") {
        // `Steve[/127.0.0.1:50000]`
        let (name, address) = who.split_once('[')?;
        return address
            .ends_with(']')
            .then(|| player(name.trim_end()))?
            .map(Event::LoggedIn);
    }
    if let Some((name, _)) = text.split_once(" lost connection: ") {
        return player(name).map(Event::Left);
    }
    if let Some(name) = text.strip_suffix(" left the game") {
        return player(name).map(Event::Left);
    }
    let name = text.strip_suffix(" joined the game")?;
    // `Steve (formerly known as Alex)`
    let name = match name.split_once(" (formerly known as ") {
        Some((name, old)) if old.ends_with(')') => name,
        _ => name,
    };
    player(name).map(Event::Joined)
}

/// Removes `§a`, and what colors a terminal: `ESC [ 32 m`.
fn without_colors(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else if c == '\u{1b}' {
            if chars.next() == Some('[') {
                chars.find(char::is_ascii_alphabetic);
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_old_and_new_versions() {
        let name = || "Steve_1".to_string();
        for (line, expected) in [
            (
                "[12:00:00] [Server thread/INFO]: Done (3.2s)! For help, type \"help\"",
                Event::Ready,
            ),
            (
                "2013-01-01 12:00:00 [INFO] Done (5,123s)! For help, type \"help\" or \"?\"",
                Event::Ready,
            ),
            ("[12:00:00 INFO]: Done (1.0s)!", Event::Ready),
            (
                "[25Dec2026 12:00:00.123] [Server thread/INFO] [minecraft/DedicatedServer]: Done (1s)!",
                Event::Ready,
            ),
            (
                "[12:00:00] [Server thread/INFO]: Steve_1[/127.0.0.1:50000] logged in with entity id 1 at (0.5, 64.0, 0.5)",
                Event::LoggedIn(name()),
            ),
            (
                "2012-05-01 12:00:00 [INFO] Steve_1 [/127.0.0.1:50000] logged in with entity id 1 at (0.5, 64.0, 0.5)",
                Event::LoggedIn(name()),
            ),
            (
                "[12:00:00] [Server thread/INFO]: Steve_1[IP hidden] logged in with entity id 1 at (0, 0, 0)",
                Event::LoggedIn(name()),
            ),
            (
                "[12:00:00] [Server thread/INFO]: Steve_1 joined the game",
                Event::Joined(name()),
            ),
            (
                "[12:00:00] [Server thread/INFO]: Steve_1 (formerly known as Alex) joined the game",
                Event::Joined(name()),
            ),
            (
                "2013-09-20 12:00:00 [INFO] §eSteve_1 joined the game",
                Event::Joined(name()),
            ),
            (
                "[12:00:00] [Server thread/INFO]: Steve_1 left the game",
                Event::Left(name()),
            ),
            (
                "2012-05-01 12:00:00 [INFO] Steve_1 lost connection: disconnect.quitting",
                Event::Left(name()),
            ),
            (
                "[12:00:00] [Server thread/INFO]: Stopping the server",
                Event::Stopping,
            ),
            (
                "[12:00:00] [Server thread/ERROR]: Encountered an unexpected exception",
                Event::Crashed,
            ),
        ] {
            assert_eq!(event(line), Some(expected), "{line}");
        }
    }

    // Written by real servers: Paper, Folia, Purpur, Fabric, Quilt, NeoForge and Forge
    #[test]
    fn lines_of_other_cores() {
        for (line, expected) in [
            (
                "[14:56:27 INFO]: Done (24.303s)! For help, type \"help\"",
                Some(Event::Ready),
            ),
            (
                "\u{1b}[32m[14:56:27 INFO]: Done (24.303s)! For help, type \"help\"\u{1b}[m",
                Some(Event::Ready),
            ),
            (
                "[14:56:20 INFO]: Done preparing level \"world\" (1.302s)",
                None,
            ),
            ("[14:55:56 INFO]: Saved the game", Some(Event::Saved)),
            (
                "[15:07:40 INFO]: System chat: Saved the game",
                Some(Event::Saved),
            ),
            (
                "[14:55:56 INFO]: ThreadedAnvilChunkStorage: All dimensions are saved",
                None,
            ),
            (
                "[14:56:28 INFO]: Stopping the server",
                Some(Event::Stopping),
            ),
            ("[14:56:28 INFO]: Stopping server", Some(Event::Stopping)),
            (
                "[14:55:56 INFO]: Steve[/127.0.0.1:50000] logged in with entity id 12 at ([world]0.5, 64.0, 0.5)",
                Some(Event::LoggedIn("Steve".into())),
            ),
            (
                "[14:55:56 INFO]: Steve joined the game",
                Some(Event::Joined("Steve".into())),
            ),
            (
                "[14:55:56 INFO]: Steve lost connection: Disconnected",
                Some(Event::Left("Steve".into())),
            ),
            (
                "[13:22:39] [Server thread/INFO]: Saved the world§r",
                Some(Event::Saved),
            ),
            // Forge for 1.6
            (
                "2026-12-27 06:26:21 [INFO] [Minecraft-Server] Done (3.2s)! For help, type \"help\" or \"?\"",
                Some(Event::Ready),
            ),
            (
                "2026-12-27 06:26:21 [INFO] [Minecraft-Server] CONSOLE: Saved the world",
                Some(Event::Saved),
            ),
            (
                "2026-12-27 06:26:21 [INFO] [Minecraft-Server] <Steve> Saved the world",
                None,
            ),
            // A plugin says so of something of its own
            ("[14:55:56 INFO]: [Maps] Saved the game", None),
            ("[14:55:56 INFO]: [Maps] Done (1.0s)!", None),
            (
                "[14:57:19] [Server thread/INFO]: Done (12.1s)! For help, type \"help\"",
                Some(Event::Ready),
            ),
            (
                "[15:02:16] [Server thread/INFO] [minecraft/DedicatedServer]: Done (10.913s)! For help, type \"help\"",
                Some(Event::Ready),
            ),
            (
                "[15:02:21] [Server thread/INFO] [minecraft/MinecraftServer]: Saved the game",
                Some(Event::Saved),
            ),
            (
                "[15:02:26] [Server thread/INFO] [minecraft/MinecraftServer]: Stopping server",
                Some(Event::Stopping),
            ),
            (
                "[15:02:26] [Server thread/INFO] [minecraft/PlayerList]: Steve[/127.0.0.1:50000] logged in with entity id 1 at (0.5, 64.0, 0.5)",
                Some(Event::LoggedIn("Steve".into())),
            ),
            (
                "[15:02:26] [Server thread/INFO] [minecraft/MinecraftServer]: Steve left the game",
                Some(Event::Left("Steve".into())),
            ),
        ] {
            assert_eq!(event(line), expected, "{line}");
        }
    }

    #[test]
    fn lines_of_beta() {
        let steve = || "Steve".to_string();
        for (text, expected) in [
            (
                "Done (5012345ns)! For help, type \"help\" or \"?\"",
                Event::Ready,
            ),
            (
                "Steve [/127.0.0.1:50000] logged in with entity id 1 at (0.5, 64.0, 0.5)",
                Event::LoggedIn(steve()),
            ),
            (
                "Steve lost connection: disconnect.quitting",
                Event::Left(steve()),
            ),
            ("CONSOLE: Save complete.", Event::Saved),
            ("CONSOLE: Disabling level saving..", Event::SavingOff),
            ("CONSOLE: Stopping the server..", Event::Stopping),
        ] {
            let line = format!("2011-07-08 12:00:00 [INFO] {text}");
            assert_eq!(event(&line), Some(expected), "{line}");
            for by in ["<Steve> ", "* Steve ", "[CONSOLE] "] {
                let line = format!("2011-07-08 12:00:00 [INFO] {by}{text}");
                assert_eq!(event(&line), None, "{line}");
            }
        }
    }

    #[test]
    fn answers_about_saving() {
        for (text, expected) in [
            ("Saved the game", Event::Saved),
            ("System chat: Saved the game", Event::Saved),
            ("CONSOLE: Save complete.", Event::Saved),
            ("Automatic saving is now disabled", Event::SavingOff),
            ("Turned off world auto-saving", Event::SavingOff),
            ("Disabled level saving..", Event::SavingOff),
            ("CONSOLE: Disabling level saving..", Event::SavingOff),
            ("Saving is already turned off", Event::SavingWasOff),
            ("Saving is already turned off.", Event::SavingWasOff),
            (
                "System chat: Saving is already turned off",
                Event::SavingWasOff,
            ),
            (
                "System chat: Steve_1 joined the game",
                Event::Joined("Steve_1".into()),
            ),
        ] {
            let line = format!("[12:00:00] [Server thread/INFO]: {text}");
            assert_eq!(event(&line), Some(expected), "{line}");
        }
    }

    #[test]
    fn chat_forges_nothing() {
        for text in [
            "Alex joined the game",
            "Alex left the game",
            "Alex[/127.0.0.1:1] logged in with entity id 1 at (0, 0, 0)",
            "Alex lost connection: bye",
            "Done (1s)!",
            "Stopping the server",
            "Encountered an unexpected exception",
            "[12:00:00] [Server thread/INFO]: Alex joined the game",
            "2013-01-01 12:00:00 [INFO] Alex joined the game",
            "Saved the game",
            "Saved the world",
            "Saving is already turned off",
            "Saving is already turned off.",
            "Automatic saving is now disabled",
            "Turned off world auto-saving",
            "Disabled level saving..",
        ] {
            for by in [
                "<Steve> ",
                "[Not Secure] <Steve> ",
                "* Steve ",
                "[Steve] ",
                "[Server] ",
                "§r<Steve> ",
                "System chat: <Steve> ",
                "System chat: * Steve ",
                "System chat: [Steve] ",
            ] {
                for head in [
                    "[12:00:00] [Server thread/INFO]: ",
                    "[12:00:00] [Async Chat Thread - #0/INFO]: ",
                    "2013-01-01 12:00:00 [INFO] ",
                    "[12:00:00 INFO]: ",
                    "\u{1b}[32m[12:00:00 INFO]: ",
                    "[12:00:00] [Server thread/INFO] [minecraft/MinecraftServer]: ",
                    "[25Dec2026 12:00:00.123] [Server thread/INFO] [net.minecraft.server.MinecraftServer/]: ",
                ] {
                    let line = format!("{head}{by}{text}");
                    assert_eq!(event(&line), None, "{line}");
                }
            }
            // The second line of an entry
            assert!(text.starts_with(['[', '2']) || event(text).is_none());
        }
    }
}
