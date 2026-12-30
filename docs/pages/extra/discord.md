# extra::discord

Feature `discord` (on by default; implies `instances` and `resman-worlds`). Shows in the Discord profile what the player is doing. Everything goes to the Discord on the same computer, and nothing is printed.

```rust
use std::time::{Duration, SystemTime};
use rmlib::extra::discord::{Activity, Button, GameState, GameTracker, Picture, Presence};
use rmlib::extra::instances::{LaunchOutput, launch};

let presence = Presence::new(123456789012345678); // your application
let mut tracker = GameTracker::new();
let since = SystemTime::now();
let show = |state: &GameState| {
    let doing = match state {
        GameState::Installing => "Installing",
        GameState::Loading => "Loading",
        GameState::Menu => "In the menu",
        GameState::Singleplayer => "Singleplayer",
        GameState::Multiplayer { .. } => "Multiplayer",
        _ => return presence.set(None),
    };
    let mut activity = Activity::new("fun, 26.2", doing);
    activity.since = Some(since);
    activity.large = Some(Picture::new("launcher", "My launcher"));
    activity.buttons = vec![Button::new("Website", "https://example.org")];
    presence.set(Some(activity));
};
show(tracker.state());
launch(&prepared, None, |output| {
    if let LaunchOutput::Line(line) = output
        && tracker.line(&line.text)
    {
        show(tracker.state());
    }
})
.await?;
presence.close(Duration::from_millis(500));
```

## Presence

The application is made on the [Discord developer portal](https://discord.com/developers/applications). Its "Application ID" is no secret, and its name is what the profile says is being played. No password, key or login is needed.

| Item | Notes |
|---|---|
| `Presence::new(application)` | Looks for Discord where it usually is, on Linux also for the Flatpak and Snap ones and Vesktop |
| `Presence::at(application, channel)` | For a Discord elsewhere: its named pipe (`\\.\pipe\...`) or socket |
| `set(activity)` | Shows this instead of what was shown; `None` shows nothing. Returns at once |
| `is_shown()` | Whether Discord has taken the last activity |
| `refusal()` | What Discord said if it does not know the application. It is not asked again |
| `close(limit)` | Takes the activity away and waits for that, but not longer than `limit`. Dropping does the same without waiting |

A thread of its own talks to Discord, so a missing, closed or hanging Discord never fails or delays anything else. Discord may be opened after the game or restarted: the last activity appears by itself, usually within 20 seconds. Updates are sent at most every five seconds, and only the last one counts.

`discord_is_open(None)` says whether a Discord could be there, without connecting to it. With a path it looks for the pipe or socket given to `Presence::at`.

## Activity

| Field | What |
|---|---|
| `details`, `state` | The two lines, as `Activity::new` takes them. An empty one is left out |
| `since` | Discord shows the time passed since then. Keep the same one for every activity, and the clock goes on through all of them |
| `large`, `small` | `Picture::new(image, text)`: the name of a picture uploaded to the application, or a link with `https` of up to 256 characters. `text` is shown under the mouse |
| `buttons` | `Button::new(label, url)`: up to two, with a text of up to 32 characters and a link with `https` of up to 512. Discord shows them to others, not to the player |

Discord refuses the whole activity if a part of it is wrong. The parts may therefore come from anywhere, such as the name of a modpack:

- in the lines, line breaks and control characters become spaces, marks of text direction are dropped, what is over 128 characters ends with `…`, and a single character is put in quotes
- a picture or a button that Discord would refuse is left out, and so are links with a user name in them. `is_valid()` of both tells beforehand

Links are not fetched here: Discord loads the pictures. What is in a link is known to the site it leads to, and to everybody who sees the profile.

## State of the game

`GameTracker` follows one game. Its methods return whether `state()` changed.

| Method | Takes |
|---|---|
| `event(&PlayEvent)` | What [`Instances::prepare`](instances.md) reports: an installation gives `Installing` |
| `installing()` | For downloads without such events, as of a modpack |
| `started()` | Everything is installed: `Loading` |
| `line(&str)` | A line of the output or the log of the game |
| `exited()` | `Exited` |

| State | Found by |
|---|---|
| `Loading` | The start. A game whose log does not say that it has loaded stays there until a world or a server is opened |
| `Menu` | `Sound engine started`, the last thing before the main menu; or after a world or a server |
| `Singleplayer` | `Starting integrated minecraft server version`, until `Stopping server` |
| `Multiplayer { address }` | `Connecting to host, port`, until `Client disconnected with reason` or `Couldn't connect to server` |

`Worlds::opened()` of [resman::worlds](resman-worlds.md) tells which world is open.

`address` is a [`ServerAddress`](../core/run/command.md) as the player asked for it. It can be private: show it only if they agree.

A line counts only if the game itself wrote it: the message has to begin right after the time, the thread and, with NeoForge, a class of Minecraft. Chat has `[CHAT]` or the name of the player there, so nobody can change the state with a message. Old versions such as 1.8.9 keep the line breaks of the chat in the log; a player cannot send one, but the server they are on can.

| Minecraft | What is known |
|---|---|
| 1.20.2 and newer | Everything |
| 1.5 to 1.20.1 | Leaving a server is not in the log: `Multiplayer` stays until a world is opened, a connection fails or the game ends |
| older than 1.5 | Only that it was started |

Realms are not in the log, and a server that turns the player away while they join is, before 1.20.2, taken for one they play on. A log format of your own (`-Dlog4j.configurationFile`) can hide everything.

## A game that writes to the terminal

`run_client` leaves the output to the terminal. The same lines are in `logs/latest.log` since Minecraft 1.7:

```rust
use rmlib::extra::discord::LogTail;

let mut log = LogTail::new(spawn_dir); // before the game is started
// Every few seconds while it runs
for line in log.read() {
    tracker.line(&line);
}
```

`LogTail::new(dir)` takes the directory the game is started from and passes over what an earlier run left there. `read()` returns the whole lines written since the last call and never waits.

## Players on a server

`Players::of(&address).await` asks a server what the server list of the game asks: how many play there (`online`) and how many can (`max`). `None` if it does not answer within five seconds, or with anything but a status of up to 512 KB. A server that is only found by an SRV record in DNS may not answer. Ask no more often than once a minute.

## Is somebody there

| Item | Windows | Elsewhere |
|---|---|---|
| `idle()` | How long nobody has touched mouse and keyboard. A gamepad does not count | `None` |
| `Foreground::new().is_ours()` | Whether the window in front belongs to a program started by this one, such as the game | `None` |
