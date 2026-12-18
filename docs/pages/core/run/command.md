# core::run — Command

End-to-end command assembly and game launch.

Two building blocks (`build_argv` / `build_command`) produce the final `java` command from a `LaunchOptions` value; `run_client` actually spawns the process.

## Enable

```toml
[dependencies]
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["core"] }
```

```rust
use rmlib::core::run::{build_argv, build_command, run_client, LaunchOptions};
```

## `LaunchOptions`

```rust
pub struct LaunchOptions {
    pub version_id: String,
    pub fabric_version: Option<String>,
    pub neoforge_version: Option<String>,
    pub ram_count: String,
    pub username: String,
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
    pub custom_jvm_args: Vec<String>,
    pub custom_game_args: Vec<String>,
}
```

Everything `core::config` + `core::run` need to assemble a launch. Taken by [`build_argv`](#build_argv), [`build_command`](#build_command) and [`run_client`](#run_client). Derives `Debug`, `Clone`, `PartialEq`.

| Field | Meaning |
|---|---|
| `version_id` | Version to launch (e.g. `"1.20.1"`). |
| `fabric_version` | Fabric Loader version, if any. |
| `neoforge_version` | NeoForge version, if any. |
| `ram_count` | Heap size (e.g. `"4G"`). |
| `username` | Player name. |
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
| `java_path` | Path to a Java executable (e.g. `/usr/lib/jvm/temurin-21/bin/java`), used as `argv[0]`. `None` (or an empty string) uses `java` from `PATH`. |
| `custom_jvm_args` | Extra JVM args appended at the end. |
| `custom_game_args` | Extra game args appended at the end. |

`Default` sets `ram_count` to `"2G"`; every other field is empty, `false` or `None`. Fill in at least `version_id`, `username` and the five paths.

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

1. `prepare_paths(version_id, versions_path, assets_path, libs_path, native_path, game_path)`.
2. `load_version_data(version_id, fabric_version, neoforge_version, &paths, logs)`.
3. `resolve_environment()`.
4. `build_classpath(...)`.
5. `build_launch_context(...)`.
6. `build_arguments(...)`.
7. `assemble_argv(main_class, arguments, &context)`.
8. If `java_path` is set and non-empty, it replaces `argv[0]`.

### Returns

- `Ok(Vec<String>)` — `["java", …jvm args…, main_class, …game args…]`, with placeholders already substituted. With `java_path` set, the first element is that path.
- `Err(String)` — one of the errors from `prepare_paths` (`client json not found at …`) or `load_version_data` (`failed to read client json: …`, `failed to parse client json: …`, `missing mainClass inside json`).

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

By default it uses `java` from `PATH`; set `java_path` to launch with a custom JDK.

### Behaviour

1. Prints `Status::Task: preparing launch sequence...`.
2. Calls `build_argv` internally. On error, returns `Err(<message>)`.
3. If the argv is empty, returns `Err("empty command")`.
4. Resolves [`spawn_dir`](#launchoptionsspawn_dir) (tilde-expanded).
5. Prints `Status::Inf: spawn dir - <path>`.
6. Prints `Status::Task: spawning java process...`.
7. Spawns `Command::new(&argv[0]).args(&argv[1..]).current_dir(spawn_dir)`.
    - On spawn failure, returns `Err("failed to execute java process: <e>")`.
8. Prints `Status::Ok: instance started successfully! Press Ctrl+C to exit.`.
9. Calls `child.wait()`.
    - On success, prints `Status::Ok: game exited with status: <status>` and returns `Ok(status)`.
    - On error, returns `Err("error waiting for game process: <e>")`.

### Returns

- `Ok(ExitStatus)` — the game ran and exited. A non-zero status means the game itself failed or crashed.
- `Err(String)` — the command could not be assembled, or `java` could not be spawned or waited for. These errors are **not** printed; the caller is expected to report them.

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

## Dry-run vs real launch

| Goal | Function |
|---|---|
| Inspect the full argv before launching | `build_argv` → `Vec<String>` |
| Print a shell-ish one-liner | `build_command` → `String` |
| Actually start the game | `run_client` |

`build_argv` and `build_command` do not touch the filesystem beyond reading the version JSON and checking library presence (`prepare_paths` / `verify_libraries`). `run_client` spawns a process.

## Error handling

`build_argv` / `build_command` return `Err(String)` when the version JSON is missing, unreadable or invalid, or when `mainClass` is absent. They never panic.

`run_client` returns the same `Err(String)` from `build_argv`, plus spawn and wait errors, and `Ok(ExitStatus)` once the game exits.

## See also

- [Paths](paths.md) — `prepare_paths`, `load_version_data`
- [Classpath](classpath.md) — `build_classpath`
- [Arguments](arguments.md) — `build_arguments`, `assemble_argv`
- [Version installation](../version-install.md) — how to populate `versions/` before calling `run_client`