# extra::server

Feature `server` (on by default; implies `instances` and `resman-worlds`). Runs Minecraft servers of one's own: vanilla ones, each in a directory `<servers_path>/<name>`. The multiplayer list of the game is [resman::servers](resman-servers.md).

```rust
use rmlib::extra::server::{Properties, ServerConfig, Servers, host};

let servers = Servers::load()?;
let server = servers.create("my", &ServerConfig::new("1.21.1"), &Properties::new_server())?;
// Only if the user accepted it: rmlib::extra::server::EULA_URL
server.accept_eula()?;

servers.check_start("my")?;
servers.install("my", |event| eprintln!("{event:?}")).await?;
// In a process of its own, which nothing else runs in:
host(&servers, "my").await?;
```

From any other process:

```rust
let client = servers.connect("my")?;
let cursor = client.send("list")?;
let output = client.lines(cursor, std::time::Duration::from_secs(5))?;
client.stop()?;
```

Nothing is printed. Everything but `install` and `host` blocks for a moment.

## Directory

| File | Content |
|---|---|
| `rml-server.json` | `ServerConfig`: `version_id`, `ram`, `java`, `jvm_args`, `auto_restart`. Unknown keys are kept |
| `server.properties`, `eula.txt`, the world | Those of Minecraft |
| `server.jar` | From Mojang; replaced by `install` if it is not the one of the version |
| `logs/rml-console.log` | Output of the last start, at most 5 MiB; what was before is `rml-console.1.log` |
| `rml-host/` | State of the background process: its lock, how to reach it, the process of Java, the installed version |

## Servers

| Item | Notes |
|---|---|
| `Servers::at(dir)`, `load()` | `load` uses `servers_path`. `root()`, `dir(name)`, `names()`, `get(name)` as for instances |
| `create(name, &config, &properties)` | Names follow the rules of instances. Installs nothing |
| `save(&server)` | Checks and stores the settings. A running server uses them from its next start |
| `delete(name)` | With its worlds. A running server is refused |
| `install(name, on_event)` | `server.jar` with its size and SHA-1 checked, and Java as for instances. Without `java` in the settings it is the one Mojang names for the version, installed if absent. Needs no network when all is there. `NoServerFile` for versions before 1.2.5 |
| `check_start(name)` | Whether it could start now: not running, EULA accepted, world not open elsewhere, port free |
| `status(name)` | `ServerStatus`, also of a stopped server |
| `connect(name)` | A `ServerClient`, or `NotRunning` / `Orphaned` |
| `kill(name)` | Ends it by force and waits until it is gone |
| `wait_stopped(name, time)` | Whether it was gone within that time |
| `Server::properties()`, `save_properties` | `server.properties` |
| `Server::eula_accepted()`, `accept_eula()` | The EULA is never accepted by itself |
| `Server::world()`, `console_log()` | Paths |

`Properties` edits the format of `java.util.Properties`: `get`, `set`, `remove`, `iter`. Comments, order, unknown keys and everything that is not changed are written back as they were. `Properties::new_server()` listens on `localhost`, port 25565, with `online-mode` on and `white-list` off (new versions of Minecraft turn it on by themselves). `Address` is `localhost` (`server-ip=127.0.0.1`), `0.0.0.0` or an IP address or host name. `open_to_anyone()` tells that others can join without an account.

## Players

`Server::players(PlayerList)` reads `whitelist.json`, `ops.json`, `banned-players.json` or `banned-ips.json`, or the text file of versions before 1.7.6. `Servers::player_action(name, action, who, reason)` tells a running server by its command; of a stopped one it can only remove an entry (atomically, other fields kept). Names, addresses and reasons are checked, so that nothing else can be typed through them.

## Backups

| `Servers` | |
|---|---|
| `backup(name, keep, wait)` | Also of a running server; `wait` is how long it may take to save, usually `SAVE_TIMEOUT` |
| `backups(name)`, `restore(name, id)` | `restore` needs a stopped server and backs up what it replaces |
| `backup_before_start(name)` | Before a start, if `backup_before_start` is set and the world changed |

The backups are those of [`resman-worlds`](resman-worlds.md), from `Worlds::server(dir)`. Of a running server the background process does the whole of it (`save-off`, `save-all flush`, plain `save-all` before 1.7.2, the copy, `save-on`), so that a client that goes away leaves nothing half done. While a stopped server is backed up, restored or changed it cannot be started, and others get `ServerError::Busy`.

## Data packs

`Server::datapacks`, `add_datapack` (a zip with `pack.mcmeta`), `set_datapack` (renames to `.disabled`) and `remove_datapack`; `check_datapacks` refuses versions before 1.13. Modrinth data packs are installed with `extra::modrinth::install::install_datapack_into(id, &server.world()?, &params)`.

## Another version

`Servers::change_version(name, version, allow_downgrade, events)` of a stopped server downloads the new files, backs up the world and then replaces `server.jar`; on an error the server stays as it was. Which version is older goes by the release times of Mojang (`is_downgrade`); an older one needs `allow_downgrade`, else `ServerError::Downgrade`.

`is_secret_property(key)` tells which properties are passwords and are not to be shown.

## The background process

`host` runs until the server ends. It holds a lock that the system frees however it ends, owns the console of Java, and stops the server properly on `SIGTERM`, `SIGINT` and `SIGHUP`; if that takes over a minute it uses force. On Windows a process without a console gets no such signals.

| `ServerState` | |
|---|---|
| `Starting` | Until `Done (` in the log, or before another start after a crash |
| `Running`, `Stopping` | |
| `Stopped` | Asked to end, or ended by `stop` in the game |
| `Crashed` | Exited with an error, before it was ready, or after a crash message. Minecraft often exits with 0 then |
| `Orphaned` | The background process was killed, but its Java still runs |

With `auto_restart` a crashed server is started again after 2 seconds, at most 3 times in 10 minutes, and never after a stop that was asked for.

Players are taken from the server's own log messages. Chat is always logged after the name of its writer, so it cannot imitate them.

The Java of an orphaned server is recognised by its process number and start time, so another process that got the number later is never touched. A second start is refused; `kill` ends it, on Unix with `SIGTERM` first, on which Minecraft saves the world. On systems that do not tell the start time (other than Linux, macOS and Windows) `Orphaned::verified` is false and nothing is ended. If the record is gone too, the world's `session.lock` still prevents a second start.

## ServerClient

| Method | Notes |
|---|---|
| `status()` | |
| `send(command)` | One line without control characters. Returns the cursor its output begins at |
| `lines(after, wait)` | The lines after a cursor, 0 for all that are kept (2000). Without any it waits up to `wait`, at most 20 seconds. `next` is the cursor for the next call. The text is as the server wrote it: remove control characters before showing it |
| `stop()` | Asks the server to save and end; does not wait. See `Servers::wait_stopped` and `STOP_TIMEOUT` |

## Protocol

The process listens on 127.0.0.1 at a random port. Port and a random 256-bit key are in `rml-host/control.json`, readable by the owner only and removed at exit. A connection carries one request and one answer, each a line of JSON; a request has at most 32 KiB and 5 seconds.

```json
{"key": "…", "op": "status"}
{"key": "…", "op": "send", "command": "say hi"}
{"key": "…", "op": "lines", "after": 12, "wait": 5000}
{"key": "…", "op": "backup", "keep": 5, "wait": 60000}
{"key": "…", "op": "stop"}
{"key": "…", "op": "kill"}
```

The answer has `"ok": true` and the fields of the result, or `"ok": false` and an `error`.

## Icon

The chosen icon is stored as `icon` in `rml-server.json`. Its copy, `server-icon.png`, is what players see in their server list after a restart.

| Method | Notes |
|---|---|
| `icon(name)` | The name of the chosen icon, `None` if none. Its file may be gone |
| `icon_path(name)` | The picture: the chosen icon, else `server-icon.png`, else `unknown`; `None` if there is none. An invalid stored name counts as none |
| `set_icon(name, icon)` | Stores the choice (`None` removes it) and keeps `server-icon.png` in step. Returns a `ServerIcon`. `icon` must exist in `icons_dir()`, else `InvalidSettings` |

`ServerIcon` says what happened to `server-icon.png`:

| Variant | Meaning |
|---|---|
| `Copied` | The chosen icon is now what players see |
| `KeptOwn` | The file was not written by rml, so it is not touched |
| `WrongSize` | Not 64x64 PNG: the icon is not copied, and an earlier copy by rml is removed |
| `NothingToCopy` | No icon, or `unknown`: there is no copy |

A copy is recorded by its SHA-1 in `rml-server.json` (`icon_sha1`), so only a file rml wrote is ever replaced or removed.

## Old versions

Log4j in the servers of 1.7 to 1.18 has a hole that players can use through the chat (Log4Shell). `install` gets the [log configuration of Mojang](https://www.minecraft.net/en-us/article/important-message--security-vulnerability-java-edition) that closes it for 1.7 to 1.16.5, and `host` starts them with it; 1.17 and 1.18 get a JVM option.
