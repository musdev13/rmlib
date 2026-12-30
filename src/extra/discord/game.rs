use crate::core::run::ServerAddress;
use crate::extra::instances::PlayEvent;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GameState {
    Installing,
    /// A game without sound, or older than Minecraft 1.7, does not tell when it is done.
    Loading,
    Menu,
    /// Also in a world opened to others.
    Singleplayer,
    /// The address is as the player typed it and may be private.
    Multiplayer {
        address: ServerAddress,
    },
    Exited,
}

/// Follows a game by its log, which tells the world and the server since Minecraft 1.5.
#[derive(Debug, Clone)]
pub struct GameTracker {
    state: GameState,
}

impl Default for GameTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl GameTracker {
    pub fn new() -> Self {
        Self {
            state: GameState::Loading,
        }
    }

    pub fn state(&self) -> &GameState {
        &self.state
    }

    /// This and the methods below return whether the state changed.
    pub fn event(&mut self, event: &PlayEvent) -> bool {
        match event {
            PlayEvent::ResolvingLoader(_)
            | PlayEvent::InstallingMinecraft { .. }
            | PlayEvent::InstallingLoader { .. }
            | PlayEvent::InstallingJava { .. }
            | PlayEvent::Install(_) => self.installing(),
            _ => false,
        }
    }

    /// For a download without events, such as a modpack.
    pub fn installing(&mut self) -> bool {
        self.change(GameState::Installing)
    }

    pub fn started(&mut self) -> bool {
        self.change(GameState::Loading)
    }

    pub fn line(&mut self, line: &str) -> bool {
        let state = match said(line) {
            Some(Said::Singleplayer) => GameState::Singleplayer,
            Some(Said::Multiplayer(address)) => GameState::Multiplayer { address },
            Some(Said::Loaded) if self.state == GameState::Loading => GameState::Menu,
            Some(Said::WorldClosed) if self.state == GameState::Singleplayer => GameState::Menu,
            Some(Said::Disconnected) => GameState::Menu,
            _ => return false,
        };
        self.change(state)
    }

    pub fn exited(&mut self) -> bool {
        self.change(GameState::Exited)
    }

    fn change(&mut self, state: GameState) -> bool {
        let changed = self.state != state;
        self.state = state;
        changed
    }
}

enum Said {
    Loaded,
    Singleplayer,
    Multiplayer(ServerAddress),
    WorldClosed,
    Disconnected,
}

fn said(line: &str) -> Option<Said> {
    let (thread, message) = split(line)?;
    // The server of a world also prints what its players say
    if thread == "Server thread" {
        return if message.starts_with("Starting integrated minecraft server version ") {
            Some(Said::Singleplayer)
        } else if message == "Stopping server" {
            Some(Said::WorldClosed)
        } else {
            None
        };
    }
    if let Some(address) = message.strip_prefix("Connecting to ") {
        return self::address(address).map(Said::Multiplayer);
    }
    // The last thing before the menu, whether it worked or not
    if message == "Sound engine started" || message.starts_with("Error starting SoundSystem") {
        return Some(Said::Loaded);
    }
    (message.starts_with("Client disconnected with reason: ")
        || message == "Couldn't connect to server")
        .then_some(Said::Disconnected)
}

/// `host, port`, as the game writes it.
fn address(text: &str) -> Option<ServerAddress> {
    let (host, port) = text.rsplit_once(", ")?;
    let port: u16 = port.parse().ok()?;
    format!("[{host}]:{port}").parse().ok()
}

fn group(text: &str) -> Option<(&str, &str)> {
    text.strip_prefix('[')?.split_once(']')
}

/// The thread and the message; what players say has a mark or a name before it.
fn split(line: &str) -> Option<(&str, &str)> {
    if line.starts_with(|c: char| c.is_ascii_digit()) {
        return split_old(line);
    }
    let (first, rest) = group(line)?;
    let (thread, rest) = if first.contains('/') {
        (first, rest)
    } else {
        group(rest.strip_prefix(' ')?)?
    };
    let (thread, _level) = thread.rsplit_once('/')?;
    if let Some(message) = rest.strip_prefix(": ") {
        return Some((thread, message));
    }
    // NeoForge and Forge name the class too; a mod is not to be believed
    let (class, rest) = group(rest.strip_prefix(' ')?)?;
    if !class.starts_with("minecraft/") && !class.starts_with("net.minecraft.") {
        return None;
    }
    Some((thread, rest.strip_prefix(": ")?))
}

/// 1.5 to 1.6.4: `2013-06-30 12:33:21 [SERVER] [INFO] message`.
fn split_old(line: &str) -> Option<(&str, &str)> {
    let time = |c: char| c.is_ascii_digit() || matches!(c, '-' | ':' | ' ');
    let (side, rest) = group(line.trim_start_matches(time))?;
    let (_level, rest) = group(rest.strip_prefix(' ')?)?;
    let thread = match side {
        "SERVER" => "Server thread",
        "CLIENT" => "Client thread",
        _ => return None,
    };
    Some((thread, rest.strip_prefix(' ')?))
}
