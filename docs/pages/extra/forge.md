# extra::forge

Forge version listing and installation, for Minecraft 1.6 and newer.

Forge publishes an **installer** JAR for each release. Over the years it had three forms, and this module reads all of them by itself instead of starting the installer: old installers have no command line for a client.

## Enable

```toml
[dependencies]
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["core", "forge"] }
```

```rust
use rmlib::extra::forge::{fetch_list, install};
```

## `fetch_list`

```rust
pub async fn fetch_list(version_id: &str) -> Result<Vec<String>, ErrorType>
```

Lists available Forge versions for a given Minecraft version.

### Parameters

| Parameter | Meaning |
|---|---|
| `version_id` | Minecraft version (e.g. `"1.20.1"`). |

### Behaviour

1. Refuses a Minecraft version before 1.6, without a request.
2. Downloads `https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml`.
3. Takes the `<version>` entries that begin with the Minecraft version, and leaves out its name: `1.20.1-47.4.32` is `47.4.32`, `1.7.10-10.13.4.1614-1.7.10` is `10.13.4.1614`. Modpacks and Prism Launcher use the same short names.
4. Sorts them by their numbers, newest first: the file has them in no particular order.

### Returns

- `Ok(Vec<String>)` — Forge versions, newest first. Empty if Forge has none for that Minecraft version.
- `Err(ErrorType::Http)` — the version list cannot be fetched.
- `Err(ErrorType::InvalidData)` — the Minecraft version is before 1.6, or the response is not UTF-8 or not valid XML.

See [Error type](../core/version.md#error-type).

The first entry is what `rml` calls `latest`. The *recommended* builds of the Forge site are not marked in the list.

## `install`

```rust
pub async fn install(
    version_id: String,
    forge_version: String,
    versions_path_option: Option<PathBuf>,
    libs_path_option: Option<PathBuf>,
    assets_path_option: Option<PathBuf>,
) -> Result<(), ErrorType>
```

Installs a Forge-enabled version.

### Parameters

| Parameter | Meaning |
|---|---|
| `version_id` | The vanilla Minecraft version to base on (e.g. `"1.20.1"`). |
| `forge_version` | The Forge version as in `fetch_list` (e.g. `"47.4.32"`). |
| `versions_path_option` | Override the versions directory. `None` uses `versions_path` from `paths.json`. |
| `libs_path_option` | Override the libraries directory. `None` uses `libs_path` from `paths.json`. |
| `assets_path_option` | Override the assets directory. `None` uses `assets_path` from `paths.json`. |

### The three kinds of installers

| Forge | What the installer has | What is done with it |
|---|---|---|
| 1.6 to 1.12.2, up to `14.23.5.2847` | `install_profile.json` with the profile, and the JAR of Forge | The JAR is taken out, the libraries are downloaded |
| 1.12.2 since `14.23.5.2851` | Also `version.json`, and libraries in `maven/` | The same |
| 1.13 and newer | Also *steps*: Java programs that make the client of Forge out of that of Mojang | The programs are downloaded and run one after another |

### Behaviour

1. **Soft-installs the vanilla base version**, with its Java, see [Version installation](../core/version-install.md#install).
2. Stops if this Forge is there already and all its files are as they were installed.
3. Downloads the installer into a temporary directory in `versions/modloaders/forge/` and checks its SHA-1.
4. Takes the libraries out of the installer and downloads the others to `libs/modloaders/forge/`. Files with the right SHA-1 are not downloaded again.
5. Runs the steps in the temporary directory, with the Java of the base version. A step has to exit without an error and to make its files with the SHA-1 that the installer names. The output is printed to stderr, and on Windows no console window opens.
6. Copies what the steps made to `libs/modloaders/forge/`.
7. Writes the profile to `versions/modloaders/forge/<version_id>/<forge_version>.json`. This is the last thing, so an installation that was interrupted does not count as one: run `install` again, and it goes on with what is missing.

The temporary directory is removed at the end, whether the install succeeded or failed.

Paths out of an installer cannot lead outside of these directories, and no file in it may unpack to more than 512 MiB.

### Returns

- `Ok(())` — the vanilla base and Forge are installed.
- `Err(ErrorType::Incomplete { libraries, assets })` — some library or asset downloads failed. Run `install` again to continue.
- `Err(ErrorType::Java(_))` — Forge is installed, but the Java of the vanilla base is not, see [`core::java`](../core/java.md#install_java). The steps ran with `java` from `PATH`.
- `Err(ErrorType::Installer)` — `java` could not be started, or a step failed or made a damaged file. The message names the step and ends with the last lines of its output.
- `Err(ErrorType::InvalidData)` — the Minecraft version is before 1.6, there is no such Forge or it has no installer, or the installer is damaged.
- `Err(ErrorType)` — another fatal error: a download → `Http`, or a directory or file that cannot be written → `Io`.

See [Error type](../core/version.md#error-type).

### Requirements

- **Java**, since 1.13. The base install puts the right one into `runtime_path`; if it could not, `java` must be on `PATH`.
- **Network access** to `maven.minecraftforge.net`, and to the servers of Mojang: a step of some versions downloads the mappings from there.
- **Disk space** for the client in several forms, a few hundred MB while the steps run.

### Example

```rust
use rmlib::extra::forge::{fetch_list, install};

let versions = fetch_list("1.20.1").await?;
let forge = versions.first().cloned().expect("no Forge for 1.20.1");
install("1.20.1".into(), forge, None, None, None).await?;
```

## What ends up on disk

After a successful Forge install for `1.20.1` / `47.4.32`:

```text
versions/
├── 1.20.1/                          # vanilla base, written by core::install
│   ├── 1.20.1.json
│   └── 1.20.1.jar
└── modloaders/forge/1.20.1/
    └── 47.4.32.json                 # Forge profile

libs/
├── (vanilla libraries)              # written by core::install
└── modloaders/forge/
    └── (Forge libraries, and the client that the steps made)
```

The profile is that of the installer with one more key, `files`: the files Forge finds by itself, without the classpath. `extra::instances` checks them before a launch, and [`clean`](instances-tools.md) keeps them.

## Launching

Set the `forge_version` field of `core::run::LaunchOptions`:

```rust
use rmlib::core::run::{LaunchOptions, run_client};

let opts = LaunchOptions {
    version_id: "1.20.1".to_string(),
    forge_version: Some("47.4.32".to_string()),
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

- Forge up to 1.12.2 has one string with all arguments of the game, `minecraftArguments`. It takes the place of the arguments of the vanilla version.
- A `client_jar` can be given up to 1.12.2: Forge changes the game while it starts. Since 1.13 it has a client of its own, and `client_jar` is refused.
- The protection from Log4Shell depends on the Log4j that is loaded: some releases of Forge bring a newer one than the game has.

## Interaction with other features

- **`forge` implies `core`.**
- **One loader at a time.** At the CLI level, `--fabric`, `--quilt`, `--neoforge` and `--forge` are `conflicts_with` each other. In `LaunchOptions`, Forge is used only if no other loader is set.
- **`server`** installs Forge servers with the official installer and does not need this feature, see [server](server.md).

## Notes

- **1.5.2 and older are not supported.** Their Forge needs files that its own servers no longer have.
- **The hashes of installers up to 1.14.4 (`28.1.15`) are wrong** for what the steps make. For those only the presence of the files is checked.

## See also

- [NeoForge](neoforge.md) — a fork of Forge for 1.20.1 and newer
- [Fabric](fabric.md), [Quilt](quilt.md) — other loaders
- [core::run — Paths](../core/run/paths.md) — how the Forge profile is picked up at launch time
- [core::version — Installation](../core/version-install.md) — the vanilla base install
- [Features](../getting-started/features.md) — `forge` feature
