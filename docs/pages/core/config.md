# core::config

Launcher configuration: where versions, libraries, assets and Java runtimes live on disk.

The configuration file is a small JSON document stored under the platform config directory:

- Linux / macOS: `~/.config/rml/paths.json`
- Windows: `%APPDATA%\rml\paths.json`

It contains these string fields:

```json
{
  "versions_path": "~/rml/versions",
  "assets_path": "~/rml/assets",
  "libs_path": "~/rml/libs",
  "auth_path": "~/rml/auth",
  "runtime_path": "~/rml/runtime",
  "instances_path": "~/rml/instances",
  "servers_path": "~/rml/servers"
}
```

`~` is expanded when the values are used, not when the file is written.

## Enable

```toml
[dependencies]
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["core"] }
```

```rust
use rmlib::core::config::{init, Paths, check_config, get_versions_path, get_libs_path, get_assets_path, get_auth_path, get_runtime_path, try_get_runtime_path};
use rmlib::core::config::{configured_instances_path, configured_servers_path, get_servers_path, path_overrides, set_path, set_path_overrides, PathOverrides, PATH_KEYS};
```

## `DEFAULT_PATHS_CONFIG`

```rust
pub static DEFAULT_PATHS_CONFIG: LazyLock<serde_json::Value>
```

The default configuration content, as a `serde_json::Value`:

```json
{
  "versions_path": "~/rml/versions",
  "assets_path": "~/rml/assets",
  "libs_path": "~/rml/libs",
  "auth_path": "~/rml/auth",
  "runtime_path": "~/rml/runtime",
  "instances_path": "~/rml/instances",
  "servers_path": "~/rml/servers"
}
```

Useful if you need to render the defaults to a string yourself:

```rust
use rmlib::core::config::DEFAULT_PATHS_CONFIG;

let pretty = serde_json::to_string_pretty(&*DEFAULT_PATHS_CONFIG).unwrap();
```

## Path overrides

```rust
pub struct PathOverrides {
    pub versions: Option<PathBuf>,
    pub libs: Option<PathBuf>,
    pub assets: Option<PathBuf>,
    pub auth: Option<PathBuf>,
    pub runtime: Option<PathBuf>,
    pub instances: Option<PathBuf>,
    pub servers: Option<PathBuf>,
}

pub fn set_path_overrides(overrides: PathOverrides)
pub fn path_overrides() -> PathOverrides
```

Directories used instead of those in `paths.json` by the whole process, without changing the file. Empty by default. `Paths::load`, `get_instances_path`, `get_servers_path` and everything built on them apply them; `Paths::configured()`, `configured_instances_path()` and `configured_servers_path()` return the values of the file alone. Directories set in an instance's `rml.json` still win. `rmlib` reads no environment variables for this.

## `set_path`

```rust
pub const PATH_KEYS: [&str; 7] // versions_path, assets_path, libs_path, auth_path, runtime_path, instances_path, servers_path
pub fn set_path(key: &str, value: Option<&str>) -> Result<(), ConfigError>
```

Writes one key of `paths.json` atomically; `None` puts the default back. The file is created with the defaults if absent, and unknown keys are kept. A key not in `PATH_KEYS` is `ConfigError::InvalidKeyPath`; an empty value, or a file that is not a JSON object, is `ConfigError::TypeMismatch`. No files are moved.

## `get_instances_path`

```rust
pub fn get_instances_path() -> Result<String, ConfigError>
```

`instances_path` from `paths.json`, or `~/rml/instances` when the file or the key is absent. The key is optional: `Paths` does not carry it and existing files stay valid.

## `get_servers_path`

```rust
pub fn get_servers_path() -> Result<String, ConfigError>
```

`servers_path` in the same way, by default `~/rml/servers`: where the [servers](../extra/server.md) are.

## `Paths`

```rust
pub struct Paths {
    pub versions: String,
    pub libs: String,
    pub assets: String,
    pub auth: String,
    pub runtime: String,
}
```

The raw (unexpanded) values from `paths.json`. Derives `Debug`, `Clone`.

- `versions` — the `versions_path` field.
- `libs` — the `libs_path` field.
- `assets` — the `assets_path` field.
- `auth` — the `auth_path` field.
- `runtime` — the `runtime_path` field: where [`core::java`](java.md) installs Java.

### `Paths::load`

```rust
pub fn load() -> Result<Self, ConfigError>
```

Loads `paths.json`, creating it from `DEFAULT_PATHS_CONFIG` if it does not exist.

Returns:

- `Ok(Paths { versions, libs, assets, auth, runtime })` — the five fields as stored (possibly `~/rml/...`).
- `Err(ConfigError)` — I/O error while creating or reading the file, parse error, or a missing or mistyped field (mapped to `ConfigError::KeyNotFound` / `ConfigError::TypeMismatch`).

`auth_path` and `runtime_path` are soft-migrated: if the file predates them and a key is absent, `load` returns its default (`~/rml/auth`, `~/rml/runtime`) **without rewriting the file**. A present-but-wrong-typed field is still reported as `TypeMismatch`. Use `Paths::init(false)` to persist the fields, or `check_config` to require `auth_path` strictly.

```rust
use rmlib::core::config::Paths;

let paths = Paths::load().unwrap();
println!("versions: {}", paths.versions);
```

### `Paths::init`

```rust
pub fn init(force: bool) -> Result<(), ConfigError>
```

Creates the configuration file if it does not exist, and fills in missing fields of an existing one.

- `force = false` — creates the file if missing. If it already exists, any of the four required keys that are absent are added with their default values; existing values are preserved. A file that is already complete is not rewritten.
- `force = true` — rewrites the file with `DEFAULT_PATHS_CONFIG`, discarding any user edits.

A present-but-wrong-typed field is reported as `ConfigError::TypeMismatch`; the file is not modified in that case.

Returns `Ok(())` on success, `Err(ConfigError)` on I/O failure or a malformed field.

```rust
use rmlib::core::config::Paths;

// First-time setup. Adds missing fields, keeps existing values.
Paths::init(false).unwrap();

// Reset to defaults.
Paths::init(true).unwrap();
```

### `Paths::versions_pathbuf`

```rust
pub fn versions_pathbuf(&self) -> PathBuf
```

Returns `versions` with `~` expanded and the path normalized. Does **not** create the directory.

```rust
use rmlib::core::config::Paths;

let paths = Paths::load().unwrap();
let versions: std::path::PathBuf = paths.versions_pathbuf();
assert!(versions.is_absolute());
```

### `Paths::libs_pathbuf`

```rust
pub fn libs_pathbuf(&self) -> PathBuf
```

Same as `versions_pathbuf`, but for `libs`.

### `Paths::assets_pathbuf`

```rust
pub fn assets_pathbuf(&self) -> PathBuf
```

Same as `versions_pathbuf`, but for `assets`.

### `Paths::auth_pathbuf`

```rust
pub fn auth_pathbuf(&self) -> PathBuf
```

Same as `versions_pathbuf`, but for `auth`.

### `Paths::runtime_pathbuf`

```rust
pub fn runtime_pathbuf(&self) -> PathBuf
```

Same as `versions_pathbuf`, but for `runtime`.

## `init`

```rust
pub fn init(force: bool)
```

Convenience wrapper that calls `Paths::init(force)` and prints status messages to stdout / stderr.

- On success, prints a hint pointing to `~/.config` or `%APPDATA%`.
- On failure, prints the error to stderr; does **not** panic.

Prefer `Paths::init` directly if you want to handle the error programmatically.

```rust
rmlib::core::config::init(false);
```

## `get_versions_path`

```rust
pub fn get_versions_path() -> Result<String, ConfigError>
```

Shorthand for `Paths::load()?.versions`.

```rust
let versions = rmlib::core::config::get_versions_path()?;
```

## `get_libs_path`

```rust
pub fn get_libs_path() -> Result<String, ConfigError>
```

Shorthand for `Paths::load()?.libs`.

```rust
let libs = rmlib::core::config::get_libs_path()?;
```

## `get_assets_path`

```rust
pub fn get_assets_path() -> Result<String, ConfigError>
```

Shorthand for `Paths::load()?.assets`.

```rust
let assets = rmlib::core::config::get_assets_path()?;
```

## `get_auth_path`

```rust
pub fn get_auth_path() -> Result<String, ConfigError>
```

Shorthand for `Paths::load()?.auth`.

```rust
let auth = rmlib::core::config::get_auth_path()?;
```

## `get_runtime_path`

```rust
pub fn get_runtime_path() -> String
```

Returns the `runtime_path` string from `paths.json`, where Java runtimes are installed. If the config cannot be read, returns the default `~/rml/runtime`. It does not panic.

## `try_get_runtime_path`

```rust
pub fn try_get_runtime_path() -> Result<String, ConfigError>
```

Same value, but reports a broken config, like the other `get_*_path` functions.

## `check_config`

```rust
pub fn check_config() -> Result<(), ConfigError>
```

Strictly validates `paths.json`: the file must exist, parse as JSON, and contain the four string fields `versions_path`, `libs_path`, `assets_path` and `auth_path`. `runtime_path` may be absent, but if present it must be a string.

Unlike `Paths::load`, no defaults are substituted — a file created before `auth_path` existed is reported as invalid. A file created before `runtime_path` existed is still valid. Use this to diagnose a broken configuration; use `Paths::load` to read it.

Returns `Ok(())` when the configuration is valid, or the first `ConfigError` describing the problem:

| Error | Meaning |
|---|---|
| `ConfigError::Io(_)` | The file does not exist or cannot be read. |
| `ConfigError::Parse(_)` | The file is not valid JSON. |
| `ConfigError::KeyNotFound(k)` | Field `k` is missing (`versions_path`, `libs_path`, `assets_path` or `auth_path`). |
| `ConfigError::TypeMismatch { .. }` | A field exists but is not a string. |

```rust
use rmlib::core::config::check_config;

match check_config() {
    Ok(()) => println!("config is valid"),
    Err(e) => eprintln!("config error: {e}"),
}
```

## Example: first run

A typical "first launch" flow:

```rust
use rmlib::core::config::{Paths, init};

init(false);

let paths = Paths::load().expect("config is unreadable");
println!("versions: {:?}", paths.versions_pathbuf());
println!("libs:     {:?}", paths.libs_pathbuf());
println!("assets:   {:?}", paths.assets_pathbuf());
println!("auth:     {:?}", paths.auth_pathbuf());
println!("runtime:  {:?}", paths.runtime_pathbuf());
```

After this, the five directories are the values the launcher will use for installation, launches and authentication. They are not created — `core::version::install` creates them on demand.

## Error type

Functions that can fail return `musutils::fs::config::ConfigError`:

| Variant | Cause |
|---|---|
| `ConfigError::Io(_)` | The file cannot be created, read or written. |
| `ConfigError::Parse(_)` | The file is not valid JSON, or `DEFAULT_PATHS_CONFIG` failed to serialize (should not happen). |
| `ConfigError::KeyNotFound(_)` | A required field is missing. `Paths::load` soft-migrates a missing `auth_path` and `runtime_path`; `check_config` reports a missing `auth_path`. |
| `ConfigError::TypeMismatch { .. }` | A field exists but is not a string. |
| `ConfigError::InvalidKeyPath(_)` | `set_path` was given an unknown key. |

## See also

- [Installation](../getting-started/installation.md)
- [core::run — Paths](run/paths.md) — how these strings are used at launch time.

## Sizes of the directories

`core::dir_size` tells what the data takes.

```rust
pub fn data_dirs() -> Result<Vec<(DataDir, PathBuf)>, ConfigError>
pub fn dir_size(dir: &Path, cancel: &CancellationToken) -> Option<DirSize>
```

`DataDir` is `Versions`, `Assets`, `Libraries`, `Runtimes`, `Instances` or `Servers`. `DirSize` has `bytes` (file lengths), `files` and `unreadable` (entries that could not be read and are left out). Links inside the directory are not followed; a missing directory is empty. It blocks: run it on a blocking thread, and cancel the token to get `None`.

```rust
use rmlib::core::{cancellation::CancellationToken, dir_size::{data_dirs, dir_size}};

let cancel = CancellationToken::new();
for (kind, dir) in data_dirs()? {
    let Some(size) = dir_size(&dir, &cancel) else { break };
    println!("{kind:?}: {} bytes in {} files", size.bytes, size.files);
}
```
