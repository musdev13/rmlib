# extra::quilt

Quilt Loader version listing and installation.

Quilt is a mod loader that also runs most Fabric mods. Installing a Quilt-enabled launch has two parts: install the vanilla version the mod loader will run on, and install the Quilt profile and its libraries on top. This module does both.

## Enable

```toml
[dependencies]
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["core", "quilt"] }
```

```rust
use rmlib::extra::quilt::{fetch_list, install, latest};
```

## `fetch_list`

```rust
pub async fn fetch_list(version_id: &str) -> Result<Vec<String>, ErrorType>
```

Lists available Quilt Loader versions for a given Minecraft version.

### Parameters

| Parameter | Meaning |
|---|---|
| `version_id` | Minecraft version (e.g. `"1.20.1"`). |

### Behaviour

1. Requests `https://meta.quiltmc.org/v3/versions/loader/<version_id>`.
2. Parses the JSON array response.
3. Extracts `loader.version` from each entry and sorts them, newest first.

### Returns

- `Ok(Vec<String>)` — Quilt Loader version strings, newest first, betas included (`0.30.0-beta.2`); the API lists them in no particular order. An empty vector means Quilt has no loader releases for that Minecraft version.
- `Err(ErrorType::Http)` — the manifest cannot be fetched or is not valid JSON.
- `Err(ErrorType::InvalidData)` — the response is not an array.

See [Error type](../core/version.md#error-type).

### Example

```rust
use rmlib::extra::quilt::{fetch_list, latest};

let loaders = fetch_list("1.20.1").await?;
if let Some(latest) = latest(&loaders) {
    println!("latest Quilt Loader for 1.20.1: {latest}");
}
```

## `latest`

```rust
pub fn latest(releases: &[String]) -> Option<&String>
```

The newest release that is not a beta or another pre-release (no `-` in its version), else the first of the list. A good default for the `quilt_version` parameter of `install` and the `quilt_version` field of `core::run::LaunchOptions`.

## `install`

```rust
pub async fn install(
    version_id: String,
    quilt_version: String,
    versions_path_option: Option<PathBuf>,
    libs_path_option: Option<PathBuf>,
    assets_path_option: Option<PathBuf>,
) -> Result<(), ErrorType>
```

Installs a Quilt-enabled version.

### Parameters

| Parameter | Meaning |
|---|---|
| `version_id` | The vanilla Minecraft version to base on (e.g. `"1.20.1"`). |
| `quilt_version` | The Quilt Loader version (e.g. `"0.29.2"`). |
| `versions_path_option` | Override the versions directory. `None` uses `versions_path` from `paths.json`. |
| `libs_path_option` | Override the libraries directory. `None` uses `libs_path` from `paths.json`. |
| `assets_path_option` | Override the assets directory. `None` uses `assets_path` from `paths.json`. |

### Behaviour

1. **Soft-installs the vanilla base version.** Calls `core::version::install::install` with `soft = true, iclient = true, ilibs = true, iassets = true, alibs = 150, aassets = 350`. This ensures the vanilla client JAR, vanilla libraries, assets and natives are on disk.
2. Resolves the three directories (tilde-expanded).
3. Creates `versions/modloaders/quilt/<version_id>/`.
4. Creates `libs/modloaders/quilt/`.
5. Fetches `https://meta.quiltmc.org/v3/versions/loader/<version_id>/<quilt_version>/profile/json` — the Quilt profile for that specific loader version.
6. Writes the profile JSON to `versions/modloaders/quilt/<version_id>/<quilt_version>.json`.
7. Iterates the profile's `libraries`, resolves each Maven coordinate with `build_maven_path`, and downloads each library to `libs/modloaders/quilt/<maven-path>`, with SHA-1 verification where the profile provides it.
8. Skips libraries already on disk (that is the `soft = true` behaviour inherited from the downloader).

### Returns

- `Ok(())` — the vanilla base, the Quilt profile and all libraries are installed.
- `Err(ErrorType::Incomplete { libraries, assets })` — Quilt is installed, but some library or asset downloads failed, including those of the vanilla base. The fields hold the number of failed libraries and assets.
- `Err(ErrorType::Java(_))` — Quilt is installed, but the Java of the vanilla base is not, see [`core::java`](../core/java.md#install_java).
- `Err(ErrorType)` — a fatal error: the vanilla base (see [Version installation](../core/version-install.md#install)), the profile fetch → `Http`, or a directory or file that cannot be written → `Io`.

See [Error type](../core/version.md#error-type).

### Library download errors

Library and asset downloads are **not** fatal, neither for the vanilla base nor for Quilt. On failure, `install` prints a `Status::Err: … installation finished with N error(s); rerun install to retry failed downloads` line, continues, and returns `ErrorType::Incomplete` at the end. Re-running `install` with the same parameters resumes the download (already-present libraries are skipped).

### Example

```rust
use rmlib::extra::quilt::install;

// Use defaults from core::config.
install("1.20.1".into(), "0.29.2".into(), None, None, None).await?;

// Or override paths explicitly.
use std::path::PathBuf;
install(
    "1.20.1".into(),
    "0.29.2".into(),
    Some(PathBuf::from("/tmp/versions")),
    Some(PathBuf::from("/tmp/libs")),
    Some(PathBuf::from("/tmp/assets")),
).await?;
```

## What ends up on disk

After a successful Quilt install for `1.20.1` / `0.29.2`:

```text
versions/
├── 1.20.1/                      # vanilla base, written by core::install
│   ├── 1.20.1.json
│   └── 1.20.1.jar
└── modloaders/quilt/1.20.1/
    └── 0.29.2.json              # Quilt profile, written by this module

libs/
├── (vanilla libraries)          # written by core::install
└── modloaders/quilt/
    └── (Quilt libraries)       # written by this module
```

To launch with Quilt, set the `quilt_version` field of `core::run::LaunchOptions` to `Some("0.29.2".to_string())`. `load_quilt_version_data` will then find the profile at `versions/modloaders/quilt/1.20.1/0.29.2.json` and use its `mainClass` and libraries.

## End-to-end flow

```rust
use rmlib::core::run::{LaunchOptions, run_client};
use rmlib::extra::quilt::{fetch_list, install, latest};

// 1. Pick a loader version.
let loaders = fetch_list("1.20.1").await?;
let loader = latest(&loaders).cloned().expect("no Quilt loader for 1.20.1");

// 2. Install.
install("1.20.1".into(), loader.clone(), None, None, None).await?;

// 3. Launch.
let opts = LaunchOptions {
    version_id: "1.20.1".to_string(),
    quilt_version: Some(loader),
    ram_count: "4G".to_string(),
    username: "Player".to_string(),
    versions_path: "~/rml/versions".to_string(),
    assets_path: "~/rml/assets".to_string(),
    libs_path: "~/rml/libs".to_string(),
    native_path: "~/rml/libs/natives".to_string(),
    game_path: "~/.minecraft".to_string(),
    ..Default::default()
};
run_client(&opts).await?;
```

## Interaction with other features

- **`quilt` implies `core`.** `install` uses `core::version::install::install` to prepare the vanilla base.
- **`ely` is orthogonal.** The `ely` / `betafix` flags in `core::run` work with Quilt the same way they work with vanilla; nothing here depends on them.
- **`neoforge` conflicts.** At the CLI level, `--fabric`, `--quilt`, `--neoforge` and `--forge` are `conflicts_with` each other. At the API level, setting more than one in `LaunchOptions` is a caller error: Fabric goes before Quilt, and Quilt before NeoForge and Forge.

## Notes

- **Quilt's API is version-pinned.** The `<version_id>/<quilt_version>/profile/json` URL only returns a profile for valid combinations. `fetch_list` is the reliable way to enumerate the valid `quilt_version` values.
- **Soft install is always on.** `install` does not have a `soft` parameter; it is hard-coded to `soft = true` for both the vanilla base and the Quilt libraries. Re-running it is safe and cheap (already-present files are skipped).
- **No uninstall.** There is no `uninstall` function — deleting `versions/modloaders/quilt/<version_id>/` and `libs/modloaders/quilt/` is what "uninstall" would do.

## See also

- [Fabric](fabric.md) — the same API and layout
- [NeoForge](neoforge.md), [Forge](forge.md) — same shape, different source
- [core::run — Paths](../core/run/paths.md) — how the Quilt profile is picked up at launch time
- [core::version — Installation](../core/version-install.md) — the vanilla base install
- [Features](../getting-started/features.md) — `quilt` feature
