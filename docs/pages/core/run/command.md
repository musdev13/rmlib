# core::run — Command

End-to-end command assembly and game launch.

Two building blocks (`build_argv` / `build_command`) produce the final `java` command from a `LaunchOptions` value; `run_client` actually spawns the process.

## Enable

```toml
[dependencies]
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["core"] }
```

```rust
use rmlib::core::run::{build_argv, build_command, run_client, spawn_client, LaunchOptions, GameHandle, GameLine, GameStream};
```

## `LaunchOptions`

```rust
pub struct LaunchOptions {
    pub version_id: String,
    pub fabric_version: Option<String>,
    pub quilt_version: Option<String>,
    pub neoforge_version: Option<String>,
    pub forge_version: Option<String>,
    pub ram_count: String,
    pub username: String,
    pub profile_name: Option<String>,
    pub uuid: String,
    pub xuid: String,
    pub token: String,
    pub ely: bool,
    pub betafix: bool,
    pub versions_path: String,
    pub assets_path: String,
    pub libs_path: String,
    pub native_path: String,
    pub game_path: String,
    pub spawn_path: Option<String>,
    pub java_path: Option<String>,
    pub runtime_path: Option<String>,
    pub custom_jvm_args: Vec<String>,
    pub custom_game_args: Vec<String>,
    pub version_json: Option<String>,
    pub client_jar: Option<String>,
}
```

Everything `core::config` + `core::run` need to assemble a launch. Taken by [`build_argv`](#build_argv), [`build_command`](#build_command), [`run_client`](#run_client) and [`spawn_client`](#spawn_client). Derives `Debug`, `Clone`, `PartialEq`.

| Field | Meaning |
|---|---|
| `version_id` | Version to launch (e.g. `"1.20.1"`). |
| `fabric_version` | Fabric Loader version, if any. |
| `quilt_version` | Quilt Loader version, if any. Not used when `fabric_version` is set. |
| `neoforge_version` | NeoForge version, if any. |
| `forge_version` | Forge version, if any. Not used when another loader is set. |
| `ram_count` | Heap size (e.g. `"4G"`). |
| `username` | Player name. |
| `profile_name` | Saved account profile selector, when credentials came from one. |
| `uuid` | Player UUID. |
| `xuid` | Xbox user ID. |
| `token` | Access token. |
| `ely` | Enable Ely.by `authlib-injector` path. |
| `betafix` | Enable the beta-fix proxy. |
| `versions_path` | Versions directory (raw string, `~` allowed). |
| `assets_path` | Assets directory. |
| `libs_path` | Libraries directory. |
| `native_path` | Natives directory. |
| `game_path` | Game directory. |
| `spawn_path` | The working directory for the spawned `java` process. `None` uses `game_path`. `~` and `..` are handled by `musutils::fs::expand`. |
| `java_path` | Path to a Java executable (e.g. `/usr/lib/jvm/temurin-21/bin/java`), used as `argv[0]`. `~` is expanded. `None` (or an empty string) uses the Java installed in `runtime_path`, then a fitting Java on the system (see [`find_system_java`](../java.md#find_system_java)), else `java` from `PATH`. |
| `runtime_path` | Java runtimes directory (see [`core::java`](../java.md)). If set and `java_path` is not, the Java of the version installed there is used, else a fitting Java on the system. `None` looks for neither and uses `java` from `PATH`. |
| `custom_jvm_args` | Extra JVM args appended at the end. |
| `custom_game_args` | Extra game args appended at the end. |
| `version_json` | A version JSON used instead of the installed one, see [files given directly](#files-given-directly). |
| `client_jar` | A client JAR used instead of the installed one. |

`Default` sets `ram_count` to `"2G"`; every other field is empty, `false` or `None`. Fill in at least `version_id`, `username` and the five paths.

`run_client` and `run_client_to_log` print the resolved launch configuration before
spawning Java. This includes profile and player IDs, Ely.by/Betacraft state, Java,
paths, loaders and custom arguments. Tokens are abbreviated to six leading and six
trailing characters; short tokens are masked. Escape sequences and control characters
in the values are left out.

### Example

```rust
use rmlib::core::config;
use rmlib::core::run::LaunchOptions;

let libs = config::get_libs_path();
let opts = LaunchOptions {
    version_id: "1.20.1".to_string(),
    ram_count: "4G".to_string(),
    username: "Steve".to_string(),
    versions_path: config::get_versions_path(),
    assets_path: config::get_assets_path(),
    native_path: format!("{libs}/natives"),
    libs_path: libs,
    game_path: "~/.minecraft".to_string(),
    ..Default::default()
};
```

### `LaunchOptions::spawn_dir`

```rust
pub fn spawn_dir(&self) -> &str
```

Returns the working directory of the launch — `spawn_path`, or `game_path` if it is `None`. The value is returned as stored, without expanding `~`.

## Files given directly

`version_json` replaces `versions/<id>/<id>.json`. `inheritsFrom` is still looked up in `versions_path`, and may name the version of the same id. `version_id` still picks the loader profile and, when `native_path` is empty, the natives.

The client JAR is, in this order: `client_jar`; with `version_json`, the file of the same name and extension `.jar` beside it; the installed one. It stands on the classpath instead of the installed JAR. With NeoForge `client_jar` is an error and a JAR beside the JSON is not used: NeoForge does not take the game from it. The same goes for Forge since Minecraft 1.13.

Both paths may start with `~` or be relative to the current directory; they are made absolute. A file that is missing or not a regular file is an error. Nothing is installed or copied for them, and libraries that are not on disk are left out, as always.

### `launch_files`

```rust
pub fn launch_files(
    version_id: Option<&str>,
    version_json: Option<&str>,
    client_jar: Option<&str>,
) -> Result<LaunchFiles, String>
```

Checks the files, makes their paths absolute and names the version: `version_id`, else the `id` of the JSON, else its file name. With a JAR and neither of the other two, the JSON of the same name beside the JAR is used. Put the three fields of `LaunchFiles` into `LaunchOptions`.

### `missing_libraries`

```rust
pub fn missing_libraries(version_json: &str, libs_path: &str) -> Result<usize, String>
```

How many libraries that the JSON lists for this system are not in `libs_path`. Those of the versions it inherits from are not counted.

## `build_argv`

```rust
pub fn build_argv(opts: &LaunchOptions, logs: bool) -> Result<Vec<String>, String>
```

Returns the full `java` argument vector for the launch — the same vector `run_client` would execute.

### Parameters

| Parameter | Meaning |
|---|---|
| `opts` | The launch to assemble, see [`LaunchOptions`](#launchoptions). |
| `logs` | If `true`, suppresses informational messages during assembly. |

Internally:

1. `prepare_paths(version_id, versions_path, assets_path, libs_path, native_path, game_path)`, with [`version_json` and `client_jar`](#files-given-directly) in place of the installed files.
2. `load_version_data(version_id, fabric_version, neoforge_version, &paths, logs)`, or `load_quilt_version_data(version_id, quilt_version, &paths, logs)` for Quilt and `load_forge_version_data(version_id, forge_version, &paths, logs)` for Forge.
3. Checks the file of [`prepare_log_config`](#prepare_log_config), if the version needs one.
4. `resolve_environment()`.
5. `build_classpath(...)`.
6. `build_launch_context(...)`.
7. `build_arguments(...)`.
8. `assemble_argv(main_class, arguments, &context)`.
9. If `java_path` is set and non-empty, it replaces `argv[0]`. Otherwise, if `runtime_path` is set and the Java of the version is installed there, that Java does.

### Returns

- `Ok(Vec<String>)` — `["java", …jvm args…, main_class, …game args…]`, with placeholders already substituted. With `java_path` set, the first element is that path.
- `Err(String)` — one of the errors from `prepare_paths` (`client json not found at …`) or `load_version_data` (`failed to read client json: …`, `failed to parse client json: …`, `missing mainClass inside json`, `Fabric … is not installed for …`), or the file of [`prepare_log_config`](#prepare_log_config) is missing or damaged.

### Example

```rust
use rmlib::core::run::build_argv;

let argv = build_argv(&opts, false)?;

assert_eq!(argv[0], "java");
```

This is what `--just-command`-style CLI flags typically print: the same command `run_client` would run, but without spawning anything.

## `build_command`

```rust
pub fn build_command(opts: &LaunchOptions, logs: bool) -> Result<String, String>
```

Same as `build_argv`, but returns the arguments joined into a single string for display.

- Same parameters.
- Same `Ok` / `Err` semantics.
- Each argument containing a space is wrapped in `"…"`; the rest are emitted verbatim.

### Example

```rust
use rmlib::core::run::build_command;

let cmd = build_command(&opts, false)?;

println!("{cmd}");
// java -Xmx4G -Djava.library.path=… -cp … net.minecraft.client.main.Main --username Steve …
```

## `run_client`

```rust
pub async fn run_client(opts: &LaunchOptions) -> Result<ExitStatus, String>
```

Assembles the command (exactly as `build_argv` would), then spawns a Java executable and waits for it to exit.

By default it uses `java` from `PATH`; set `runtime_path` to use the Java installed by [`core::java`](../java.md), or `java_path` to launch with a custom JDK.

The game shares the console and stdin of the current process, as with [`spawn_client`](#spawn_client) without captured output. Its stdout and stderr are printed to those of the current process as they come, but without escape sequences, colors included, and without control and text direction characters: a chat message or a mod cannot control the terminal. On Windows text in the system code page is printed correctly too. Waiting does **not** block a runtime thread.

### Behaviour

1. Prints `Status::Task: preparing launch sequence...`.
2. Calls [`prepare_log_config`](#prepare_log_config) and `build_argv` internally. On error, returns `Err(<message>)`.
3. If the argv is empty, returns `Err("empty command")`.
4. Resolves [`spawn_dir`](#launchoptionsspawn_dir) (tilde-expanded).
5. Prints `Status::Inf: spawn dir - <path>`.
6. Prints `Status::Task: spawning java process...`.
7. Spawns `argv[0]` with `argv[1..]` in that directory.
    - On spawn failure, returns `Err("failed to execute java process: <e>")`.
8. Prints `Status::Ok: instance started successfully! Press Ctrl+C to exit.`.
9. Waits for the game to exit, and up to 2 seconds more for its output if a process it started keeps it open.
    - On success, prints `Status::Ok: game exited with status: <status>` and returns `Ok(status)`.
    - On error, returns `Err("error waiting for game process: <e>")`.

### Returns

- `Ok(ExitStatus)` — the game ran and exited. A non-zero status means the game itself failed or crashed.
- `Err(String)` — the file of [`prepare_log_config`](#prepare_log_config) could not be downloaded, the command could not be assembled, the sounds of a version before 1.6 could not be copied, or `java` could not be spawned or waited for. These errors are **not** printed; the caller is expected to report them.

### Example

```rust
use rmlib::core::run::{LaunchOptions, run_client};

// Use the system `java` from PATH.
run_client(&opts).await?;

// Or use a specific JDK.
let opts = LaunchOptions {
    java_path: Some("/usr/lib/jvm/temurin-21/bin/java".to_string()),
    ..opts
};
let status = run_client(&opts).await?;
println!("game exited: {status}");
```

## `spawn_client`

```rust
pub async fn spawn_client(opts: &LaunchOptions, capture_output: bool) -> Result<GameHandle, String>
```

Assembles the command (exactly as `build_argv` would), spawns a Java executable and returns without waiting for it to exit. Prints nothing.

Versions before 1.6 play sounds only from `<game_path>/resources`, so their assets are copied there before the launch, about 50 MB. Files that already exist are not replaced. If you start the game yourself with the result of `build_argv`, this is not done.

### Parameters

| Parameter | Meaning |
|---|---|
| `opts` | The launch to start, see [`LaunchOptions`](#launchoptions). |
| `capture_output` | If `true`, the game's stdout and stderr are read with [`GameHandle::next_line`](#gamehandlenext_line), stdin is closed, and on Windows no console window opens. If `false`, the game uses the stdin, stdout and stderr of the current process; what it prints is not cleaned, unlike in `run_client`. |

With `capture_output = true`, read the lines until `None`. Up to 4096 lines wait in a queue; when it is full, the game stops at its next line of output until the lines are read.

### Returns

- `Ok(GameHandle)` — the game was started.
- `Err(String)` — the file of [`prepare_log_config`](#prepare_log_config) could not be downloaded, the command could not be assembled, the sounds could not be copied (`could not copy sounds to <path>: <e>`), or `java` could not be spawned (`failed to execute java process: <e>`).

Must be called from within a Tokio runtime.

### Example

```rust
use std::sync::Arc;
use rmlib::core::run::spawn_client;

let game = Arc::new(spawn_client(&opts, true).await?);

let log = Arc::clone(&game);
tokio::spawn(async move {
    while let Some(line) = log.next_line().await {
        println!("[{:?}] {}", line.stream, line.text);
    }
});

let status = game.wait().await?;
println!("game exited: {status}");
```

## `prepare_log_config`

```rust
pub async fn prepare_log_config(opts: &LaunchOptions) -> Result<(), String>
```

Downloads the file that protects the game from Log4Shell, if the version needs one and it is not in `<assets_path>/log_configs` yet. [`install`](../version-install.md#install) downloads it with the assets; `run_client` and `spawn_client` call this function for versions installed before. `build_argv` and `build_command` do not, and return an error without the file: call it before them.

Log4Shell is a hole in Log4j that other players can use through the chat. The protection depends on the Log4j in the classpath, that of the mod loader if it brings one, or on the oldest one in the version JSON if none is installed:

| Log4j | Minecraft | Protection |
|---|---|---|
| 2.0-beta9 | 1.7–1.11.2 | `log4j2_17-111.xml` of Mojang. Messages with `${...}` are not logged |
| 2.8.1 | 1.12–1.16.5 | `log4j2_112-116.xml` of Mojang. Messages are logged as they are |
| 2.14.1 | 1.17–1.18.1 | `-Dlog4j2.formatMsgNoLookups=true` |

A `-Dlog4j.configurationFile` in `custom_jvm_args` replaces the file, and with it the protection. The file is needed all the same.

A path with a comma, `#`, `%`, `?` or letters outside of ASCII is passed as an address, `file:///C:/a%2Cb/...`: Log4j does not always find the file otherwise.

## `GameHandle`

```rust
pub struct GameHandle { /* private */ }
```

Handle to a running game. Produced by [`spawn_client`](#spawn_client).

- Every method takes `&self`, so the handle can be shared in an `Arc` — one task reads the output while another waits for the game or kills it.
- Dropping the handle does **not** stop the game. It keeps running, but its exit status is no longer available.

### `GameHandle::pid`

```rust
pub fn pid(&self) -> Option<u32>
```

Returns the process ID, or `None` if the OS did not report one.

### `GameHandle::next_line`

```rust
pub async fn next_line(&self) -> Option<GameLine>
```

Waits for the next output line and returns it without the line break.

- Returns `None` once the game has closed its output, or immediately if the output is not captured.
- Bytes that are not valid UTF-8 are replaced — the game may log in the system code page.

### `GameHandle::kill`

```rust
pub fn kill(&self)
```

Kills the game process. Returns immediately; use `wait` to know when the process has exited.

### `GameHandle::wait`

```rust
pub async fn wait(&self) -> Result<ExitStatus, String>
```

Waits for the game to exit. Can be called more than once and from several tasks.

Returns:

- `Ok(ExitStatus)` — the game exited.
- `Err(String)` — waiting for the process failed (`error waiting for game process: <e>`).

### `GameHandle::try_wait`

```rust
pub fn try_wait(&self) -> Option<Result<ExitStatus, String>>
```

Same as `wait`, but does not wait — returns `None` while the game is still running.

## `GameLine`

```rust
pub struct GameLine {
    pub stream: GameStream,
    pub text: String,
}
```

One line of the game's output. Derives `Debug`, `Clone`, `PartialEq`, `Eq`, `Serialize`.

| Field | Meaning |
|---|---|
| `stream` | `GameStream::Stdout` or `GameStream::Stderr`. Serialized as `"stdout"` / `"stderr"`. |
| `text` | The line without the line break. |

## Dry-run vs real launch

| Goal | Function |
|---|---|
| Inspect the full argv before launching | `build_argv` → `Vec<String>` |
| Print a shell-ish one-liner | `build_command` → `String` |
| Actually start the game | `run_client` |
| Start the game and read its output or kill it | `spawn_client` → `GameHandle` |

`build_argv` and `build_command` do not touch the filesystem beyond reading the version JSON and checking the presence of libraries and of the [Log4Shell protection](#prepare_log_config) (`prepare_paths` / `verify_libraries`). `run_client` and `spawn_client` spawn a process.

## Error handling

`build_argv` / `build_command` return `Err(String)` when the version JSON is missing, unreadable or invalid, when `mainClass` is absent, when the profile of the requested Fabric, Quilt, NeoForge or Forge version is not installed, or when the file of [`prepare_log_config`](#prepare_log_config) is missing or damaged. They never panic.

`run_client` returns the same `Err(String)` from `build_argv`, plus spawn and wait errors, and `Ok(ExitStatus)` once the game exits.

## See also

- [Paths](paths.md) — `prepare_paths`, `load_version_data`
- [Classpath](classpath.md) — `build_classpath`
- [Arguments](arguments.md) — `build_arguments`, `assemble_argv`
- [Version installation](../version-install.md) — how to populate `versions/` before calling `run_client`

## Launch extras

`LaunchExtras` adds what `LaunchOptions` does not carry. Start from `LaunchExtras::default()` and set the fields you need:

| Field | Effect |
|---|---|
| `quick_play` | `QuickPlay::Multiplayer(ServerAddress)` or `QuickPlay::Singleplayer(world)` |
| `resolution` | Initial window size |
| `demo` | Demo mode |
| `quick_play_log` | `quickPlayPath` for versions that record quick play sessions |
| `wrapper` | `Option<Vec<String>>`: a command put before Java, such as `gamemoderun`; `None` or empty for none |
| `env` | Variables added to the environment of the game |
| `menu` | [The in-game menu](../../extra/ingame.md), feature `ingame`; off unless enabled |

```rust
use rmlib::core::run::{LaunchExtras, LaunchOptions, QuickPlay, build_argv_with};

let mut extras = LaunchExtras::default();
extras.quick_play = Some(QuickPlay::Multiplayer("example.org:25565".parse()?));
let argv = build_argv_with(&LaunchOptions::default(), &extras, false)?;
```

`build_argv_with`, `build_command_with`, `spawn_client_with`, `run_client_with` and `run_client_to_log_with` take it; the functions without `_with` pass the default, which changes nothing.

Version JSON rules with `features` are matched by `check_rules_with_features`. When a version has no rule for a request, the window size becomes `--width/--height`, a server `--server/--port` and the demo mode `--demo`. Opening a world has no such fallback and is an error before 1.20.

A `wrapper` whose program is not found is an error of every `_with` function, also of `build_argv_with`. `build_command_with` writes the variables before the command, for a POSIX shell. `GameHandle::kill` on Linux also ends the processes a wrapper started. `is_env_name` tells which variable names are accepted: letters, digits and `_`.
