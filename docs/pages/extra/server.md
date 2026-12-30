# extra::server

Feature `server` (on by default; implies `instances` and `resman-worlds`). Runs Minecraft servers of one's own, each in a directory `<servers_path>/<name>`. A server is vanilla, or has a core: a loader for mods (Fabric, Quilt, NeoForge, Forge) or a server for plugins (Paper, Folia, Purpur), or runs a [jar of your own](#a-jar-of-your-own). The multiplayer list of the game is [resman::servers](resman-servers.md).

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

With a core, use `create_with_core` and a `CoreChoice`:

```rust
use rmlib::extra::server::{CoreChoice, ServerCore};

let core = CoreChoice::new(ServerCore::Paper, None);
servers.create_with_core("my", &ServerConfig::new("1.21.1"), &Properties::new_server(), &core)?;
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
| `rml-server.json` | `ServerConfig`: `version_id`, `ram`, `java`, `jvm_args`, `auto_restart`, and the core: `core`, `core_version`, `jar`, `loads`. Unknown keys are kept |
| `server.properties`, `eula.txt`, the world | Those of Minecraft |
| `server.jar` | The jar that starts the server: Mojang's for vanilla, Fabric and Quilt (which use it as the game jar), the core's for Paper, Folia and Purpur. Replaced by `install` or `change` if it is not the chosen one |
| `mods/`, `plugins/` | The content of the core. Never touched by `change` |
| `logs/rml-console.log` | Output of the last start, at most 5 MiB; what was before is `rml-console.1.log` |
| `rml-host/` | State of the background process: its lock, how to reach it, the process of Java, the installed version and core |

## Cores

`ServerCore` is `Vanilla` (the default), `Fabric`, `Quilt`, `NeoForge`, `Forge` for mods, `Paper`, `Folia`, `Purpur` for plugins, and `Custom` for [a jar of your own](#a-jar-of-your-own). `as_str()` and `parse()` (any case) give the stored name, `title()` the name to show, `content_dir()` the directory it loads from (`mods`, `plugins`, `None` for vanilla and custom).

Files come from: Mojang for `server.jar` of vanilla and of Fabric and Quilt; PaperMC's Fill API for Paper and Folia; the Purpur API for Purpur; the Fabric and Quilt meta APIs and their Maven repositories; the Maven repositories of NeoForge and Forge. Every download is hash-checked: SHA-1 and size for Mojang's files, SHA-256 or SHA-1 where the source gives one. Purpur gives only an MD5 for its jar, so that is all that is checked. The official installers of NeoForge and Forge run with `--installServer` and download the rest themselves; Forge is offered for Minecraft 1.6 and newer.

| Item | Notes |
|---|---|
| `core_builds(core, version)` | `CoreBuild { id, stable }` of a core for a Minecraft version, newest first. Vanilla and custom have none |
| `default_build(&builds)` | The newest stable build, else the newest of all |
| `CoreChoice { core, build }`, `CoreChoice::new(core, build)` | `build: None` is the newest stable build at install time. A chosen build is kept until another is asked for |
| `create_with_core(name, &config, &properties, &choice)` | As `create`, with a core. Whether the core has the build is only found by `install`; ask `core_builds` before |
| `Servers::core(name)`, `Server::core()` | The chosen `CoreChoice` |
| `Servers::installed_core(name)` | `InstalledCore { core, version, build }`, what is installed, which need not be what the settings ask for. `build` is `None` for vanilla. `None` before the first `install` |

Settings: `core` is stored only for a core that is not vanilla; `core_version` only for a chosen build. Unknown core names and builds that are not valid are `InvalidSettings`. A core that does not exist for the version, or has no such build, is `NoCoreBuild`; a failed download or install of a core is `Core`.

`install` never moves to a newer build by itself: an installed build stays while the settings name no build or the same one. If the core has no stable build for the version, the newest unstable one is used and `stable` is false. `ServerEvent::ChosenBuild { core, build, stable }` tells which build is going to be installed; `DownloadingLibraries`, `RunningInstaller` and `DownloadingServer` tell what else is going on.

## A jar of your own

`ServerCore::Custom` runs a server jar that the user brings: for versions before 1.2.5, of which Mojang offers no server file, and for cores that rmlib does not know. The jar stays in the directory of the server under its own name. rmlib never downloads, replaces, renames or deletes it, and the user may replace it at any time. It has to be one that `java -jar` starts.

| Item | Notes |
|---|---|
| `Servers::create_custom(name, &config, &properties, jar)` | A new server with a copy of the jar at this path |
| `Servers::found()` | `FoundServer { name, dir, jars, version }`: directories in `servers_path` that hold a jar but no `rml-server.json` |
| `Servers::adopt(name, &config, jar)` | Makes a server of such a directory. Adds `rml-server.json`, and `server.properties` if there is none; changes nothing else |
| `guess_version(jar)` | The Minecraft version from the `version.json` in the jar or from its name, `None` if neither tells. `found` also looks at the name of the directory: `beta 1.7.3` is `b1.7.3` |
| `CoreChoice::custom(jar)` | The choice, with `jar` the file name |
| `ServerChange::jar` | Another jar in the directory, also to turn a server into a custom one |

`version_id` is still needed: it decides on Java and on the protection against [Log4Shell](#log4shell). `install` checks that the jar is there and is a zip, and installs Java. Changing to another core is refused while there is a `server.jar`, as it would be replaced.

### What it loads

`Server::content()` is what a server loads, as a `ServerContent`: that of its core, or for a custom one, in this order:

1. what was chosen with `Servers::set_content(name, Some(content))`, stored as `loads`; `None` goes back to finding it out, `Server::chosen_content()` reads it;
2. what the jar is: the server launchers of Fabric, Quilt and Forge, Paper, Folia, Purpur, Spigot and CraftBukkit are recognised;
3. the directory `mods/` or `plugins/`, if only one of them is there, or only one has jars.

It is `None` for vanilla, and if nothing tells.

| `ServerContent` | `dir()` | `loaders()` |
|---|---|---|
| `Of(core)` | That of the core | Those of the core |
| `Plugins` | `plugins` | `spigot`, `bukkit` |
| `Mods` | `mods` | None: the files are managed, but nothing is installed or upgraded from Modrinth until the loader is chosen |

`as_str()` and `parse()` give and read `mods`, `plugins` or the name of the core; `ALL` lists them.

## Servers

| Item | Notes |
|---|---|
| `Servers::at(dir)`, `load()` | `load` uses `servers_path`. `root()`, `dir(name)`, `names()`, `get(name)` as for instances |
| `create(name, &config, &properties)` | Vanilla. Names follow the rules of instances. Installs nothing |
| `save(&server)` | Checks and stores the settings. A running server uses them from its next start |
| `delete(name)` | With its worlds. A running server is refused |
| `rename(name, new_name)` | Of a stopped server |
| `clone_server(name, new_name)` | Copies a stopped server with a free port of its own, without logs and backups. Refused if its world is a link: both would write into the same one |
| `install(name, on_event)` | Gets the files of the version and core, and Java as for instances. Each file is checked. Without `java` in the settings it is the one Mojang names for the version, installed if absent. Needs no network when all is there. `NoServerFile` for versions before 1.2.5, unless the core is `Custom` |
| `check_start(name)` | Whether it could start now: not running, EULA accepted, world not open elsewhere, port free |
| `status(name)` | `ServerStatus`, also of a stopped server. Its `core` and `build` (installed build, `None` for vanilla or before install) |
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
| `backup(name, keep, wait)` | Also of a running server; `wait` is how long it may take to save, usually `SAVE_TIMEOUT`. A running Folia is refused: it has no `save-all`, so stop it first |
| `backups(name)`, `restore(name, id)` | `restore` needs a stopped server and backs up what it replaces |
| `backup_before_start(name)` | Before a start, if `backup_before_start` is set and the world changed |

With `backup_every_hours` (1 to 720) in the settings the background process backs up the world of the running server that often and keeps the last `backup_every_keep` of these backups, 5 without it. They have the reason `Scheduled`, and only they count and are removed. The time counts across restarts; the first is made soon after the setting is made, which needs no restart. A failure is written to the console and tried again an interval later. Folia is skipped with a note.

The backups are those of [`resman-worlds`](resman-worlds.md), from `Worlds::server(dir)`. Of a running server the background process does the whole of it (`save-off`, `save-all flush`, plain `save-all` before 1.7.2, the copy, `save-on`), so that a client that goes away leaves nothing half done. Versions before 1.7.2 go on writing for some seconds after they say that the world is saved, so the copy begins only when the files have not changed for 2 seconds; this counts towards `wait`. While a stopped server is backed up, restored or changed it cannot be started, and others get `ServerError::Busy`.

Paper, Folia and Purpur keep the Nether and End beside the world, in `<world>_nether` and `<world>_the_end`, up to Minecraft 1.21.11. Backups and restores include them. Other worlds (made by plugins, or in the `world-container` of `bukkit.yml`) are not backed up.

## Worlds from elsewhere

`import_world(name, source, allow_newer)` gives a stopped server the world in a folder or zip file, a backup too. The world it had is backed up first (`BackupReason::Import`). The Nether and End are put where the core looks for them. A world last played in a newer Minecraft version is refused (`NewerWorld`) unless `allow_newer`; `version_checked` of the result is false if nothing told.

`create_from_instance(&instance, world, name, on_event)` makes a server to play a world of an instance on with others: its Minecraft version and loader, a copy of the world, the enabled mods, `config/` and a free port. Mods for clients only are left out, by their own metadata and by what Modrinth says of their hashes; `unchecked` lists those it could not be asked about. The EULA is not accepted and nothing is installed yet.

## Data packs

`Server::datapacks`, `add_datapack` (a zip with `pack.mcmeta`), `set_datapack` (renames to `.disabled`) and `remove_datapack`; `check_datapacks` refuses versions before 1.13. Modrinth data packs are installed with `extra::modrinth::install::install_datapack_into(id, &server.world()?, &params)`.

## Change

`Servers::change(name, &ServerChange, on_event)` of a stopped server changes any of the Minecraft version, the core and its build, all at once or not. Its fields:

| `ServerChange` | |
|---|---|
| `version` | The Minecraft version; `None` keeps the current one |
| `core` | The core; `None` keeps the current one |
| `build` | The build; `None` is the newest stable one, also if the server has an older build |
| `allow_downgrade` | Without it an older Minecraft version is `ServerError::Downgrade`. Going by the release times of Mojang (`is_downgrade`) |
| `jar` | The jar of a custom server, see [a jar of your own](#a-jar-of-your-own) |
| `java` | Another Java to make the change with, stored if it succeeds; `Some(None)` is the one the version needs |

An empty `ServerChange` updates the server: with nothing to change but a newer build, this is how to update a core.

The new files and Java are downloaded and checked first, then the world is backed up (`BackupReason::Update`, if there is one), and only then anything is replaced. If something fails before that, the server stays as it was. Mods and plugins stay where they are. A chosen Fabric or Quilt build stays with another Minecraft version if it supports it too.

`VersionChange` says what happened:

| Field | |
|---|---|
| `from`, `to` | Minecraft versions |
| `from_core`, `to_core` | Cores |
| `from_build`, `to_build` | Builds; `None` for vanilla, and if none was installed |
| `backup` | `BackupInfo` of the world as it was, if there was one |
| `stable` | False if the core has no stable build for the version, or another was chosen |
| `warnings` | `Vec<ChangeWarning>`, see below |

Nothing is moved or deleted for a warning; the user has to look after it.

| `ChangeWarning` | Meaning |
|---|---|
| `UnusedContent { dir, files }` | The new core does not load the jars in `mods/` or `plugins/` (`dir`). `files` counts them |
| `ContentMayNotFit { dir, files }` | The jars in it were made for another core or Minecraft version, and may not work |
| `UnseenDimensions(paths)` | The new core does not look for the Nether and End there, and makes new ones |
| `DoubledDimensions(paths)` | The Nether or End is in the world and also there; the new core refuses to start until one is moved away |
| `WorldsNotBackedUp(paths)` | Other worlds (see Backups) that are not in the backup. A Bukkit core may convert them |

`change_version(name, version, allow_downgrade, on_event)` is `change` with only the version set.

`is_secret_property(key)` tells which properties are passwords and are not to be shown.

## The background process

`host` runs until the server ends. It holds a lock that the system frees however it ends, owns the console of Java, and stops the server properly on `SIGTERM`, `SIGINT` and `SIGHUP`; if that takes over a minute it uses force. On Windows a process without a console gets no such signals.

The console is UTF-8 on every system: Java starts with `-Dfile.encoding=UTF-8` and the same for `stdin`, `stdout` and `stderr`. `jvm_args` come after them.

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

## Mods and plugins

With the feature `modrinth`. Files go to the directory of [`Server::content()`](#what-it-loads): `mods` or `plugins`. A server for which it is `None` is refused with `NoContent`, mods of an unknown loader with `Refused`.

| `Servers` | |
|---|---|
| `plan_content_install(name, project_ids, channel)` | The newest versions for the Minecraft version and core of the server, with the dependencies they require. Takes IDs, not slugs |
| `plan_content_version_install(name, project_id, version_id)` | This version; another one that is installed is replaced |
| `plan_content_upgrade(name, files, channel)` | All files if none are named |
| `apply_content(&plan, ignore_problems, on_event)` | Of a stopped server. Downloads and checks everything first, then changes the directory; a failure puts it back |
| `recover_content(name)` | Undoes a change that was killed. Starting, and every other change, does it too |

Plans are the [`UpgradePlan`](instances-snapshots.md) of instances and change nothing. A project that Modrinth marks as unsupported on servers is an error (`UpgradeError::ClientOnly`); as a dependency it is a problem of the plan, which blocks `apply_content` unless `ignore_problems` is set.

`ContentReport::replaced` is where the replaced files are kept, `rml-host/replaced`, until the next change that replaces something. The data directories of plugins are not touched.

## Modpacks

`Servers::import_mrpack(archive, name, on_progress)` makes a server of an `.mrpack`: its Minecraft version, its loader as the core, the files that are not only for the client, `overrides` and then `server-overrides`. Accept the EULA and call `install` afterwards.

The `server.properties` of the pack is kept, but address, port and `online-mode` are those of a new server, and RCON and the management server are turned off. A pack that brings `rml-server.json`, `rml-host`, `eula.txt` or `server.jar` is refused.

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

## Log4Shell

Log4j in old servers has a hole that players can use through the chat (Log4Shell). Every start gets `-Dlog4j2.formatMsgNoLookups=true`, which closes it for 1.17 and 1.18.

Servers of 1.7 to 1.16.5, custom ones too, get the [log configuration of Mojang](https://www.minecraft.net/en-us/article/important-message--security-vulnerability-java-edition), which `install` downloads and checks and `host` starts them with. Paper, Folia and Purpur builds from 2021-12-15 on (for 1.8 or newer) have a fixed Log4j; those use their own configuration instead of Mojang's. Paper's only build for 1.7.10 is not fixed, so it gets Mojang's.

## Why a server crashed

```rust
pub fn crash_report(&self, name: &str) -> Result<CrashReport, ServerError>
```

Reads `logs/rml-console.log`, `logs/latest.log`, the newest crash report and `hs_err_pid*.log` of the last run and returns the [`CrashReport`](instances-crash.md) of instances. The first finding of `analysis.findings` is the most likely cause and `evidence` the line that shows it; no finding means the cause is unknown. Besides the causes of the game there are `PortInUse`, `Eula`, `SessionLock` and `BrokenPlugin`; missing plugin dependencies, plugins for a newer version and plugins installed twice are named too. A plugin that fails does not stop a server, so such findings are `Medium`. Chat lines are not read, and no finding has a `command`. Ask it of a server whose state is `Crashed`: a server that ran well may still log errors of its plugins.

## Addresses for friends

```rust
pub fn network_addresses() -> Vec<NetworkAddress>  // { adapter, address, vpn }
impl Server { pub fn network_addresses(&self) -> Result<Vec<(NetworkAddress, SocketAddr)>, ServerError> }
pub fn lan_addresses() -> Vec<Ipv4Addr>
impl Server { pub fn lan_addresses(&self) -> Result<Vec<SocketAddr>, ServerError> }
pub fn public_ip() -> Result<IpAddr, ServerError>
```

`network_addresses` gives the IPv4 addresses of this computer in every network that is up, without any network traffic and without those of Docker and virtual machines: first the one of the default route, those of VPNs last. `adapter` is the name the system gives it, and `vpn` the program, such as `ZeroTier`, told by that name. `lan_addresses` has only the private ones, in the same order. Those of `Server` add the port and follows `server-ip`: nothing for a server that only this computer can join or that listens on a host name.

`public_ip` asks `https://api.ipify.org`, which thereby learns the address: call it only when the user asks. It sends a plain request with the client name `http-client`, waits at most 5 seconds, accepts nothing but an IP address (`ServerError::PublicIp` otherwise) and blocks, so keep it off async threads. None of these functions tests whether others can connect: a router usually needs a forwarded port.

## What waits for a restart

```rust
pub fn pending_restart(&self, name: &str) -> Result<PendingRestart, ServerError>
```

`PendingRestart` is `NotRunning`, `Unknown` (the server was started by a version that kept no record) or `Changes { properties, settings }`: the keys of `server.properties` and of `rml-server.json` (`version_id`, `ram`, `java`, `jvm_args`, `auto_restart`) that differ from those the server was started with, both empty if none do. Only names are returned, and the record `rml-host/started.json` keeps a secret such as `rcon.password` as its SHA-256. Keys the server adds while it starts do not count; a value it writes later itself, such as `white-list` after `/whitelist on`, does.

