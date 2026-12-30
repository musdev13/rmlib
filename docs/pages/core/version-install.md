# core::version::install

Downloading and installing a Minecraft version: client JAR, libraries, assets, native libraries and Java.

The full install process for a vanilla version:

1. `resolve_version_data` — pick the version (from the manifest or a local JSON).
2. `resolve_installation_paths` — compute the versions/libs/assets directories.
3. `prepare_version_files` — create directories and write the version JSON.
4. `download_client_jar` — fetch the client JAR.
5. `download_libraries` — fetch all libraries (with SHA-1 verification).
6. `extract_native_libraries` — unpack `.so` / `.dll` / `.dylib` from the libraries into `natives/`.
7. `process_assets` — fetch the asset index and all asset objects.
8. [`install_java`](java.md#install_java) — install the Java the version needs into `runtime_path`.

`install` orchestrates all of the above; `install_with` does the same and reports progress.

## Downloaded bytes

`DownloadBytes` counts the bytes of game and Java downloads; clones share the counts, so a user interface can read them while the install runs. `InstallEvent` is unchanged.

```rust
let bytes = DownloadBytes::default();
bytes.track(install_with(&options, |_| {})).await?;
println!("{} of {}", bytes.downloaded(), bytes.total());
```

`total()` grows as each stage is planned. A failed try is taken off both again. Files that are present already are not downloaded and not counted.

## Enable

```toml
[dependencies]
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["core"] }
```

```rust
use rmlib::core::version::install::{
    install, install_with, download_client_jar, download_libraries, extract_native_libraries,
    prepare_version_files, process_assets, resolve_installation_paths, resolve_version_data,
    InstallOptions, InstallEvent, InstallStage,
};
use rmlib::core::version::ErrorType;
```

## `install`

```rust
pub async fn install(opts: &InstallOptions) -> Result<(), ErrorType>
```

Installs a vanilla Minecraft version. Same as [`install_with`](#install_with) without progress events.

### Parameters

| Parameter | Meaning |
|---|---|
| `opts` | The install settings, see [`InstallOptions`](#installoptions). |

### Behaviour

- Prints progress messages (`Status::Ok` / `Status::Task` / `Status::Err` in colored output) to stdout / stderr.
- Stops at the first fatal error — in `resolve_version_data`, `resolve_installation_paths`, `prepare_version_files`, the version JSON itself, or `download_client_jar`.
- Library and asset downloads are **not** fatal. Each phase collects errors and prints them; the install continues and completes with a summary. Rerunning with the same parameters (and `soft = true`) resumes from where it left off.
- Java is installed last and is **not** fatal either: the game files are useful with any Java. A failure is printed and returned at the end.

### Returns

- `Ok(())` — every requested component was installed.
- `Err(ErrorType::Incomplete { libraries, assets })` — the install completed, but some downloads failed. The fields hold the number of failed libraries and assets. An asset index that cannot be read counts as one asset.
- `Err(ErrorType::Io(_))` of the kind `StorageFull` — there is no space for the files, see [Disk space](#disk-space).
- `Err(ErrorType::Java(_))` — the game files are installed, but Java is not, see [`install_java`](java.md#install_java). If downloads failed too, `Incomplete` is returned instead.
- `Err(ErrorType)` — a fatal error, see [Error type](version.md#error-type).

### Example

```rust
use rmlib::core::version::install::{install, InstallOptions};

let opts = InstallOptions {
    version_id: Some("1.20.1".to_string()),
    ..Default::default()
};
install(&opts).await?;
```

## `install_with`

```rust
pub async fn install_with<F>(opts: &InstallOptions, on_event: F) -> Result<(), ErrorType>
where
    F: Fn(InstallEvent) + Send + Sync,
```

Installs a vanilla Minecraft version and reports progress through `on_event`.

### Parameters

| Parameter | Meaning |
|---|---|
| `opts` | The install settings, see [`InstallOptions`](#installoptions). |
| `on_event` | Called with every [`InstallEvent`](#installevent). |

### Behaviour

- Same steps and console output as [`install`](#install).
- `on_event` is called from the task that awaits `install_with`, **never** concurrently.
- Downloads wait while `on_event` runs — keep it short.

### Returns

Same as [`install`](#install).

### Example

```rust
use rmlib::core::version::install::{install_with, InstallEvent, InstallOptions};

let opts = InstallOptions {
    version_id: Some("1.20.1".to_string()),
    ..Default::default()
};
install_with(&opts, |event| {
    if let InstallEvent::Progress { stage, done, total, .. } = event {
        println!("{stage:?}: {done}/{total}");
    }
})
.await?;
```

## `InstallOptions`

```rust
pub struct InstallOptions {
    pub version_id: Option<String>,
    pub json_path: Option<PathBuf>,
    pub versions_path: Option<PathBuf>,
    pub libs_path: Option<PathBuf>,
    pub assets_path: Option<PathBuf>,
    pub soft: bool,
    pub iclient: bool,
    pub ilibs: bool,
    pub iassets: bool,
    pub ijava: bool,
    pub runtime_path: Option<PathBuf>,
    pub alibs: usize,
    pub aassets: usize,
}
```

The settings of [`install`](#install) and [`install_with`](#install_with). Derives `Debug`, `Clone`, `PartialEq`, `Eq`.

| Field | Meaning |
|---|---|
| `version_id` | Install this version by ID (fetched from Mojang). Conflicts with `json_path`. If both are `None`, the install returns `Err(ErrorType::NoSource)`. |
| `json_path` | Install from a local JSON file. Used only if `version_id` is `None`. |
| `versions_path` | Override the versions directory. `None` uses `versions_path` from `paths.json`. |
| `libs_path` | Override the libraries directory. `None` uses `libs_path` from `paths.json`. |
| `assets_path` | Override the assets directory. `None` uses `assets_path` from `paths.json`. |
| `soft` | If `true`, skip files that already exist; the client JAR is also checked by its SHA-1. If `false`, redownload everything except the unchanged files of a Mojang Java runtime. |
| `iclient` | Download the client JAR. |
| `ilibs` | Download libraries and extract natives. |
| `iassets` | Download the asset index and asset objects. |
| `ijava` | Install the Java the version needs, see [`core::java`](java.md). |
| `runtime_path` | Override the Java runtimes directory. `None` uses `runtime_path` from `paths.json`. |
| `alibs` | Max concurrent library downloads. Suggested `150`. |
| `aassets` | Max concurrent asset downloads. Suggested `350`. |

`Default` sets `soft`, `iclient`, `ilibs`, `iassets` and `ijava` to `true`, `alibs` to `150` and `aassets` to `350`; every other field is `None`. These are the same defaults as in [`rmlib_version_install`](../ffi/install.md#rmlib_version_install).

## `InstallEvent`

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InstallEvent {
    Stage { stage: InstallStage },
    Progress { stage: InstallStage, done: usize, total: usize, errors: usize },
}
```

What [`install_with`](#install_with) passes to `on_event`.

| Variant | Sent when | JSON shape |
|---|---|---|
| `Stage` | A stage starts. | `{"type":"stage","stage":"libraries"}` |
| `Progress` | A library or asset download finishes, successfully or not. | `{"type":"progress","stage":"assets","done":10,"total":3500,"errors":0}` |

In `Progress`, `done` grows to `total`, and `errors` is the number of failed downloads. Files skipped because of `soft` are **not** counted.

## `InstallStage`

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallStage {
    Resolve,
    Client,
    Libraries,
    Natives,
    Assets,
    Java,
}
```

The stages of an install, in the order they run.

| Variant | Skipped when |
|---|---|
| `Resolve` | Never. |
| `Client` | `iclient = false` |
| `Libraries` | `ilibs = false` |
| `Natives` | `ilibs = false` |
| `Assets` | `iassets = false` |
| `Java` | `ijava = false` |

## `resolve_version_data`

```rust
pub async fn resolve_version_data(
    version_id: Option<String>,
    json_path: Option<PathBuf>,
) -> Result<(String, String), ErrorType>
```

Resolves the version to install and returns `(version_id, json_text)`.

- `Some(id)` → fetches `get_version_json(id)` from Mojang and returns its error if it fails.
- `None, Some(path)` → reads `path` (after tilde expansion), parses it, extracts the `id` field. Read error → `ErrorType::Io`, parse error → `ErrorType::Json`, missing `id` → `ErrorType::InvalidData`.
- `None, None` → `Err(ErrorType::NoSource)`.

```rust
let (id, json) = resolve_version_data(Some("1.20.1".into()), None).await?;
println!("{id}");
```

This function is exported mainly because `install` calls it; it is not usually called directly.

## `resolve_installation_paths`

```rust
pub fn resolve_installation_paths(
    versions_path_option: Option<PathBuf>,
    libs_path_option: Option<PathBuf>,
    assets_path_option: Option<PathBuf>,
) -> Result<(bool, bool, bool, PathBuf, PathBuf, PathBuf), ErrorType>
```

Resolves the three directory paths, using overrides where given and the `core::config` values otherwise.

Returns a 6-tuple:

| Position | Meaning |
|---|---|
| 0 | `true` if `versions_path_option` was `Some` |
| 1 | `true` if `libs_path_option` was `Some` |
| 2 | `true` if `assets_path_option` was `Some` |
| 3 | the resolved versions path (tilde-expanded) |
| 4 | the resolved libraries path (tilde-expanded) |
| 5 | the resolved assets path (tilde-expanded) |

Returns `Err(ErrorType::Config)` if `paths.json` cannot be loaded. The file is read only when at least one override is `None`.

The three booleans are used by `install` only to print `*` marks in the log, so you can see at a glance which paths were overridden.

```rust
use std::path::PathBuf;
use rmlib::core::version::install::resolve_installation_paths;

let (custom_v, custom_l, custom_a, versions, libs, assets) =
    resolve_installation_paths(
        Some(PathBuf::from("/tmp/versions")),
        None,
        None,
    )?;
assert!(custom_v);
assert!(!custom_l);
assert!(!custom_a);
```

## `prepare_version_files`

```rust
pub fn prepare_version_files(
    versions_path: &Path,
    libs_path: &Path,
    assets_path: &Path,
    version_id: &str,
    version_json_str: &str,
    line: &str,
) -> Result<PathBuf, ErrorType>
```

Creates the directory structure for a version and writes its JSON.

- Creates `versions_path`, `libs_path`, `assets_path` if missing.
- Creates `versions_path/<version_id>/`.
- Writes `version_json_str` to `versions_path/<version_id>/<version_id>.json`.
- Returns the version directory path.

Returns `Err(ErrorType::Io)` if a directory cannot be created or the JSON cannot be written.

`line` is the horizontal separator string used in the progress log — typically produced by `musutils::types::line::draw_colored('=', 35, Colors::Yellow)`. Pass any string; it is only used for display.

```rust
use std::path::Path;
use rmlib::core::version::install::prepare_version_files;

let dir = prepare_version_files(
    Path::new("/tmp/versions"),
    Path::new("/tmp/libs"),
    Path::new("/tmp/assets"),
    "1.20.1",
    r#"{"id":"1.20.1","mainClass":"net.minecraft.client.main.Main"}"#,
    "==========",
)?;
assert!(dir.ends_with("1.20.1"));
```

## `download_client_jar`

```rust
pub async fn download_client_jar(
    version_json: &serde_json::Value,
    version_path: &Path,
    version_id: &str,
    soft: bool,
) -> Result<(), ErrorType>
```

Downloads the client JAR (`downloads.client.url` in the version JSON) to `version_path/<version_id>.jar`.

- Reads `downloads.client.url` and `downloads.client.sha1` from `version_json`.
- Returns `Err(ErrorType::InvalidData)` if `downloads`, `client`, `sha1` or `url` is missing or the wrong type.
- With `soft = true`, if the JAR already exists and its SHA-1 matches, it is skipped.
- Otherwise calls `musutils::http::download_to_sha1` with 3 retries. Returns `Err(ErrorType::Http)` if all retries fail.

```rust
use std::path::Path;
use rmlib::core::version::install::download_client_jar;

let version_json: serde_json::Value = serde_json::from_str(&json_text)?;
download_client_jar(
    &version_json,
    Path::new("/tmp/versions/1.20.1"),
    "1.20.1",
    true,
).await?;
```

## `download_libraries`

```rust
pub async fn download_libraries(
    version_json: &serde_json::Value,
    libs_path: &Path,
    line: &str,
    alibs: usize,
    soft: bool,
) -> Result<(), Vec<HttpError>>
```

Downloads every library the version needs into `libs_path`, following each library's `downloads` metadata (or falling back to `build_maven_path`).

- Filters out libraries whose `rules` disallow the current OS/arch.
- Downloads natives for the current OS (`natives-<os>` classifiers).
- Skips native classifiers that do not match the current architecture.
- Skips files that already exist when `soft = true`.
- Uses `musutils::http::AsyncDownloader` with `alibs` concurrent workers and SHA-1 verification.

Returns:

- `Ok(())` — every download succeeded.
- `Err(Vec<HttpError>)` — one entry per failed download. The caller is expected to print the list and let the user rerun `install`.

```rust
use std::path::Path;
use rmlib::core::version::install::download_libraries;

match download_libraries(&version_json, Path::new("/tmp/libs"), "====", 150, true).await {
    Ok(()) => println!("all libraries downloaded"),
    Err(errors) => eprintln!("{} downloads failed", errors.len()),
}
```

`line` is the horizontal separator used in progress messages, same as `prepare_version_files`.

## `extract_native_libraries`

```rust
pub fn extract_native_libraries(libs_path: &Path)
```

Walks `libs_path`, opens every `.jar`, and extracts any `.so` / `.dll` / `.dylib` (whichever matches the current OS) into `libs_path/natives/`.

- Creates `libs_path/natives/` if missing.
- Skips `.jar` files that contain no native-extension files.
- Skips entries under `META-INF/`.
- Flattens the destination: files are written directly into `natives/`, not into subdirectories.
- Silently ignores I/O errors during extraction.

```rust
use std::path::Path;
use rmlib::core::version::install::extract_native_libraries;

extract_native_libraries(Path::new("/tmp/libs"));
```

This must run **after** `download_libraries`, because the native JARs must exist on disk first.

## `process_assets`

```rust
pub async fn process_assets(
    version_json: &serde_json::Value,
    assets_path: &Path,
    aassets: usize,
    soft: bool,
) -> Result<(), Vec<HttpError>>
```

Downloads the asset index and every asset object the version needs.

Steps:

1. Reads `assetIndex.id` and `assetIndex.url` from `version_json`.
2. Creates `assets_path/indexes/` and `assets_path/objects/`.
3. If the index file does not exist, downloads it from `assetIndex.url` (SHA-1-verified via the `assetIndex.sha1` field).
4. Parses the index, iterates `objects`, and downloads each object from `resources.download.minecraft.net/<first-2-chars-of-hash>/<hash>` into `objects/<first-2>/<hash>`.
5. For 1.6–1.7.2 (`assets == "legacy"`), copies each object into `assets/virtual/legacy/<resource_name>`. Assets of versions before 1.6 (`assets == "pre-1.6"`) are copied into the game directory by [`spawn_client`](run/command.md#spawn_client).
6. For 1.7–1.16.5, downloads the [log configuration](run/command.md#prepare_log_config) that protects the game from Log4Shell into `log_configs`.

Returns:

- `Ok(())` — everything downloaded (and legacy copies succeeded). Copies with the right SHA-1 are not written again.
- `Err(Vec<HttpError>)` — one entry per failed download of an object or of the log configuration (and, if the index cannot be downloaded, one entry for the index).

```rust
use std::path::Path;
use rmlib::core::version::install::process_assets;

process_assets(&version_json, Path::new("/tmp/assets"), 350, true).await.ok();
```

`soft = true` skips objects that already exist on disk. This is what makes `install` resume-friendly.

## Typical `install` flow at the API level

If you need more control than `install` gives you, call the helpers directly:

```rust
use std::path::PathBuf;
use rmlib::core::version::install::{
    download_client_jar, download_libraries, extract_native_libraries,
    prepare_version_files, process_assets, resolve_version_data,
};

let (id, json_text) = resolve_version_data(Some("1.20.1".into()), None).await?;
let version_json: serde_json::Value = serde_json::from_str(&json_text)?;

let versions = PathBuf::from("/tmp/versions");
let libs = PathBuf::from("/tmp/libs");
let assets = PathBuf::from("/tmp/assets");

let version_dir = prepare_version_files(&versions, &libs, &assets, &id, &json_text, "====")?;
download_client_jar(&version_json, &version_dir, &id, true).await?;
let _ = download_libraries(&version_json, &libs, "====", 150, true).await;
extract_native_libraries(&libs);
let _ = process_assets(&version_json, &assets, 350, true).await;
```

## Error handling summary

| Function | On failure |
|---|---|
| `install` / `install_with` | Returns `ErrorType`; library and asset errors are printed and returned as `ErrorType::Incomplete` at the end. |
| `resolve_version_data` | Returns `ErrorType` on network / JSON error; `ErrorType::NoSource` on missing arguments. |
| `resolve_installation_paths` | Returns `ErrorType::Config` if an override is missing and `paths.json` cannot be loaded. |
| `prepare_version_files` | Returns `ErrorType::Io` if a directory cannot be created or the JSON cannot be written. |
| `download_client_jar` | Returns `ErrorType::InvalidData` on missing fields, `ErrorType::Http` after 3 failed retries. |
| `download_libraries` | Returns `Err(Vec<HttpError>)`. |
| `extract_native_libraries` | Silent on I/O errors (best effort). |
| `process_assets` | Returns `Err(Vec<HttpError>)`. |

## Disk space

Before a download or a copy starts, its size is compared with the free space of the disk, for each disk separately. If there is less, nothing of that step is written, and the error is an I/O error of the kind `std::io::ErrorKind::StorageFull` in the `Io` variant of the error type:

```text
not enough space on C:\: 1.5 GiB needed, 800.0 MiB free
```

- An install checks the client JAR, the libraries, the assets and Java one after another, each time only for what still has to be written. A file that replaces another one counts with what it is larger by.
- A size that is not known is left out: that of some mod loader libraries, of what the NeoForge and Forge installers download, and of Java from Temurin once unpacked.
- Cloning and importing are not checked on Linux and macOS if the copy stays on the same disk: some file systems there copy without taking space.
- Another program can fill the disk after the check. Writing then fails with the same kind of error.

Mods and modpacks, upgrades, snapshots, cloning, importing and exporting instances, world backups and the files of servers are checked in the same way. For a server the error is the text of `ServerError::Download`.

## Verify and repair an installed version

`verify_installation(version_id, versions, libs, assets, repair)` checks the client JAR and library hashes from the installed version JSON, plus asset object hashes from the local asset index. For 1.6-1.7.2 it also checks the copies in `assets/virtual/legacy`: these versions read them and not the objects. For 1.7-1.16.5 it also checks the [log configuration](run/command.md#prepare_log_config) in `assets/log_configs`. It reports missing and corrupt paths. When `repair` is `true`, it runs only the affected client, library or asset install stages, then checks again; any remaining problem stays in the returned report.

The CLI exposes the same operation as `rml verify <VERSION_ID> [--repair]`; the FFI export is `rmlib_version_verify_installation`.

## See also

- [Version](version.md) — `get_version_json` feeds `resolve_version_data`
- [Config](config.md) — default paths
- [core::run — Paths](run/paths.md) — the same directories used at launch time
