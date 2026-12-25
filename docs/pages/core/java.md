# core::java

Installing and finding the Java a Minecraft version needs.

Every version JSON names its Java in `javaVersion`: a Mojang runtime component (e.g. `java-runtime-delta`) and the major version (e.g. `21`). `core::java` downloads that runtime into `runtime_path` (see [`core::config`](config.md)) and finds it again at launch. `runtime_path` defaults to `~/rml/runtime`.

[`install`](version-install.md#install) installs Java as its last stage, and [`run_client`](run/command.md#run_client) uses the installed Java, or a fitting Java already on the system, when `java_path` is not set and `runtime_path` is.

## Enable

`core::java` is part of the `core` feature and requires no extra flags:

```toml
[dependencies]
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["core"] }
```

```rust
use rmlib::core::java::{available_java, find_java, find_system_java, install_java, required_java, JavaRequirement};
```

## `JavaRequirement`

```rust
pub struct JavaRequirement {
    pub component: String,
    pub major: u32,
}
```

The Java a version needs. Derives `Debug`, `Clone`, `PartialEq`, `Eq`, `Serialize`.

| Field | Meaning |
|---|---|
| `component` | Mojang runtime component, e.g. `"java-runtime-delta"`. Also the directory name under `runtime_path`. |
| `major` | Major Java version, e.g. `21`. |

| Versions | `component` | `major` |
|---|---|---|
| up to 1.16.5 | `jre-legacy` | 8 |
| 1.17 | `java-runtime-alpha` | 16 |
| 1.18 – 1.20.4 | `java-runtime-gamma` | 17 |
| 1.20.5 – 1.21.x | `java-runtime-delta` | 21 |
| 26.x | `java-runtime-epsilon` | 25 |

## `required_java`

```rust
pub fn required_java(version_json: &Value) -> JavaRequirement
```

Reads `javaVersion` from a version JSON. A JSON without it is an old version, and the result is `jre-legacy`, Java 8 — the same choice the official launcher makes.

## `java_major`

`java_major(versions, version_id).await` is the Java major version a version runs on: from `versions/<id>/<id>.json` if it is installed, following `inheritsFrom` where it states none, else from the JSON fetched from Mojang. A JSON without `javaVersion` means 8.

## `find_java`

```rust
pub fn find_java(component: &str, runtime_path: &Path) -> Option<PathBuf>
```

Returns the Java executable of an installed runtime: `<runtime_path>/<component>/bin/java` (`java.exe` on Windows), or the path inside a macOS bundle: `jre.bundle/Contents/Home` of Mojang's builds and `Contents/Home` of Temurin.

### Behaviour

- A runtime counts as installed only after `install_java` has finished it: an interrupted install is **not** found.
- `component` must be a plain name. A value with `/`, `\` or `..` returns `None`.

### Returns

- `Some(path)` — the Java executable.
- `None` — the runtime is not installed.

## `find_system_java`

```rust
pub fn find_system_java(major: u32) -> Option<PathBuf>
```

Returns the Java executable of a JDK or JRE already on the system that fits Java `major` on this machine.

### Behaviour

- Java is **not** run: the version and architecture come from the `release` file in the root of the JDK or JRE (`JAVA_VERSION`, `OS_ARCH`). A Java without this file is skipped, e.g. some Java 8 builds and the `javapath` wrapper of Oracle on Windows.
- The architecture must be the one `install_java` would download, see [Sources](#sources): on macOS Apple Silicon and Windows ARM64, Java 8 and 16 must be x64. On Linux ARM64, Java 16 is replaced with 17.
- Early-access builds are skipped.
- If several builds fit, the newest one wins.

### Locations

| Where | What is checked |
|---|---|
| `JAVA_HOME` | The directory itself. |
| `PATH` | The directory above `bin/java`, with links resolved (e.g. `/usr/bin/java`). |
| Windows | `Java`, `Eclipse Adoptium`, `Microsoft` and `Zulu` in `Program Files` and `Program Files (x86)`. |
| Linux | `/usr/lib/jvm`. |
| macOS | `/Library/Java/JavaVirtualMachines` and `~/Library/Java/JavaVirtualMachines`. |
| Everywhere | `~/.jdks` (IntelliJ IDEA) and `runtime` of the official launcher in `.minecraft`. |

### Returns

- `Some(path)` — the Java executable.
- `None` — no Java on the system fits.

## Java manager API

`available_java(runtime_path)` lists complete rml-managed runtimes and detected system
JDK/JREs. Each `JavaInstall` has a selector `name`, `kind` (`Managed` or `System`),
`version` and executable path. The names are accepted by `resolve_java` and the CLI
`rml run --java`.

`component_for_major(major)` returns the default Mojang component for Java 8, 16, 17,
21 or 25. Java 27 is available through `JavaProvider::Adoptium` or
`JavaProvider::OpenJdk` with a selector such as `openjdk-27`. `install_java_runtime(component, major, runtime_path, on_event)` installs the
runtime and skips network work if its executable and local metadata are healthy. A
`component` of another `major` is an error.
`install_java_runtime_with_provider` accepts `JavaProvider::Mojang`, `Adoptium` or
`OpenJdk`. The latter two download Eclipse Temurin, an OpenJDK distribution, through
the Adoptium API on supported Windows, Linux and macOS architectures.
`install_java_for_version(version_json, provider, runtime_path, on_event)` reads
`javaVersion.component` and `javaVersion.majorVersion` from game metadata and
installs the matching runtime.

`verify_java(name, runtime_path, repair, major, on_event)` checks the runtime marker,
executable and Java `release` metadata, and the SHA-1 of every file of a Mojang build.
With `repair = true`, it downloads the damaged files of an rml-managed runtime again.
Files are compared with `.manifest.json`; without it, like in Temurin builds and in
runtimes installed by older versions of rmlib, only the first checks are done. Supply `major` when the runtime metadata is missing and the
component name has no known default major. System Java can be checked but cannot be
repaired through this API.

`remove_java_runtime(name, version, runtime_path)` removes a managed runtime by name,
exact version, or both. Version-only removal requires a unique match. System Java is
never removed. `remove_java` remains available when only a managed component name is
known.

## `install_java`

```rust
pub async fn install_java<F>(
    req: &JavaRequirement,
    runtime_path: &Path,
    soft: bool,
    max_concurrent: usize,
    on_event: F,
) -> Result<PathBuf, ErrorType>
where
    F: Fn(InstallEvent) + Send + Sync,
```

Downloads the runtime `req` into `<runtime_path>/<component>/` and returns its Java executable.

### Parameters

| Parameter | Meaning |
|---|---|
| `req` | The Java to install, usually from [`required_java`](#required_java). |
| `runtime_path` | The directory with all runtimes. |
| `soft` | If `true`, skip the install when the same build is already installed. If `false`, check its files and download only the missing and changed ones. Temurin builds are downloaded whole. |
| `max_concurrent` | Max concurrent file downloads. Suggested `150`. |
| `on_event` | Called with [`InstallEvent`](version-install.md#installevent)s: `Stage` with `InstallStage::Java`, then `Progress` per downloaded file. |

### Behaviour

- The source depends on the platform, see [Sources](#sources).
- Every file is checked: SHA-1 for Mojang builds, SHA-256 of the archive for Temurin. Paths and link targets that would leave the runtime directory are rejected.
- An installed Temurin build stays available until the archive of the new one is downloaded and checked.
- On macOS and Linux, executables get their executable bit and the links of the runtime are created.
- `on_event` is called from the task that awaits `install_java`, **never** concurrently.
- Prints progress messages to stderr, like the rest of the install.

### Returns

- `Ok(path)` — the Java executable of the installed runtime.
- `Err(ErrorType::Java(msg))` — no build for this platform, a failed download, or a broken or unsafe runtime manifest or archive. Rerunning keeps the files of a Mojang build that were already downloaded; a Temurin archive is downloaded again.
- `Err(ErrorType::Http(_))` / `Err(ErrorType::Json(_))` — the runtime list could not be fetched or read.
- `Err(ErrorType::Io(_))` — a directory or file of the runtime could not be written.

### Example

```rust
use rmlib::core::config::Paths;
use rmlib::core::java::{install_java, required_java};
use rmlib::core::version::get_version_json;

let json: serde_json::Value = serde_json::from_str(&get_version_json("1.21.4".to_string()).await?)?;
let req = required_java(&json);
let java = install_java(&req, &Paths::load()?.runtime_pathbuf(), true, 150, |_| {}).await?;
println!("Java {}: {}", req.major, java.display());
```

## Sources

| Platform | Source |
|---|---|
| Windows x64, Linux x64, macOS Intel | Mojang |
| macOS Apple Silicon | Mojang; Java 8 and 16 from the Intel builds, run through Rosetta |
| Windows ARM64 | Mojang; Java 8 and 16 from the x64 builds, run through the emulation of Windows 11 |
| Linux ARM64 | Eclipse Temurin (Adoptium): Mojang has no builds for it. Java 16 is replaced with 17 |
| Windows x86 | Mojang, up to Java 17 |
| Linux x86 | Mojang, Java 8 only |

Where no build exists, `install_java` returns `ErrorType::Java` — set `java_path` in [`LaunchOptions`](run/command.md#launchoptions) instead.

The x64 builds on ARM are what the official launcher does: old versions ship only x64 native libraries, which an ARM Java cannot load.

## Runtime directory

```text
runtime_path/
└── java-runtime-delta/
    ├── .version        # build name, written when the install is complete
    ├── .manifest.json  # Mojang's file list, for `verify_java`
    ├── bin/java
    └── ...
```

`.version` holds the build name (e.g. `21.0.7`). When there is something to download, `install_java` removes it first and writes it last, so `find_java` never returns a half-installed runtime, and `soft` compares it with the latest build to skip the install.

## Notes

- **Network required.** Mojang builds come from `launchermeta.mojang.com`, `piston-meta.mojang.com` and `piston-data.mojang.com`, Temurin builds from `api.adoptium.net` and GitHub.
- Only the latest build of a component is installed. A newer build replaces the files of the old one in place.
- `install_java` always downloads its own build, even if a fitting Java is on the system: a Java on the system is only used at launch, see [`find_system_java`](#find_system_java). Use `java_path` for a Java of your own.

## See also

- [Config](config.md) — `runtime_path`.
- [Version installation](version-install.md) — the `Java` stage of `install`.
- [Command](run/command.md) — how `run_client` picks Java.
- [FFI — Java](../ffi/java.md) — C exports for this module.
