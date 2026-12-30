# Features

`rmlib` is fully feature-gated. `core` is the base launcher; each area under `src/extra/` is its own feature; `ffi` turns on the C ABI exports.

## Feature graph

```text
core
├── ely       (implies core)
├── fabric    (implies core)
├── quilt     (implies core)
├── neoforge  (implies core)
├── forge     (implies core)
└── profiles  (implies core)
    └── instances
        ├── discord   (implies resman-worlds too)
        └── server    (implies resman-worlds too)

ffi           (independent of area features)
```

`default = ["core", "ely", "fabric", "quilt", "neoforge", "forge", "profiles", "modrinth", "curseforge", "instances", "resman", "resman-mods", "resman-resourcepacks", "resman-plugins", "resman-shaders", "resman-worlds", "resman-screenshots", "resman-servers", "server", "discord", "ingame"]`.

## `core`

The base launcher. Turns on:

- `rmlib::core::config` — configuration files and path getters.
- `rmlib::core::icons` — icon files of instances and servers.
- `rmlib::core::secret` — encryption of the saved logins.
- `rmlib::core::types` — `VersionType`, `build_maven_path`.
- `rmlib::core::version` — manifest fetching, version JSON, sorting, stripping.
- `rmlib::core::version::install` — client JAR / libraries / assets download, natives extraction, installation orchestration.
- `rmlib::core::run` — path preparation, classpath, arguments, command assembly, game launching.

`core` has **no** dependency on any `extra` area, and it must keep compiling with:

```bash
cargo build --no-default-features --features core
```

## `extra` areas

### `ely`

Ely.by authentication and the `authlib-injector` patch. Implies `core`.

- `rmlib::extra::ely::login` — authenticate with Ely.by, returns `AuthResult`.
- `rmlib::extra::ely::install_patch` — download `authlib-injector.jar` into the libs directory.
- `rmlib::extra::ely::start_beta_proxy` — start a local skin proxy for old beta versions.
- `rmlib::extra::ely::skins` — browse, upload, edit and wear skins from the Ely.by catalogue.

### `profiles`

Saved account profiles for Ely.by and Microsoft accounts. Implies `core`.

- `rmlib::extra::profiles::Profile` / `ProfileKind` — a stored account: username, uuid, access token, and optional client token / xuid / license flag.
- `rmlib::extra::profiles::{save_profile, load_profile, delete_profile, list_profiles}` — store/read profiles under `auth_path/profiles/{ely,ms}/<username>.json`, [encrypted](../core/secret.md).
- `rmlib::extra::profiles::InstanceConfig` — a sparse launch-settings file (`rml.json`), saved and loaded with `save_instance` / `load_instance`, merged with `merge_missing_from`.
- Every function has an `_at` variant taking an explicit auth directory, mirroring `core::auth`.

### `instances`

Named instances: a game directory per name with its own `rml.json`, installed and started on demand. Implies `profiles`. The loader parts need `fabric` / `quilt` / `neoforge` / `forge`, modpack import needs `modrinth`, for packs of CurseForge also `curseforge`. See [instances](../extra/instances.md).

### `server`

Minecraft servers of one's own, vanilla or with a core (Fabric, Quilt, NeoForge, Forge, Paper, Folia, Purpur): creating them, their settings and files, changing version or core, a background process that runs them, and a client to control it. Implies `instances` (for Java) and `resman-worlds`. Not to be confused with `resman-servers`, the multiplayer list of the game. See [server](../extra/server.md).

### `discord`

Shows in the Discord profile what a player is doing: installing, in a world or on a server, with pictures and buttons. Implies `instances` and `resman-worlds`. See [discord](../extra/discord.md).

### `ingame`

The [menu inside the game](../extra/ingame.md): the prebuilt Java agent, its settings and the launch argument. Implies `core`.

### `modrinth`

Modrinth API v2 client: search, project/version metadata, users, tags, dependencies and content installation. Implies `core`.

### `curseforge`

CurseForge API client: search, project and file metadata, fingerprints and content installation. The launcher passes its own API key. Implies `core`. With `modrinth` and `instances` it also adds modpacks and upgrades from CurseForge. See [curseforge](../extra/curseforge.md).

### `resman` / `resman-mods` / `resman-resourcepacks` / `resman-plugins` / `resman-shaders` / `resman-worlds` / `resman-screenshots` / `resman-servers`

Local content manager for installed mods, resource packs, shader packs, worlds, screenshots and the server list. `resman` is only a namespace; each submodule has its own feature, which implies `resman` and `core`.

- `resman::mods` (`resman-mods`) — `scan`, `scan_dir`, `info_from_file`, `info_by_id`, `enable` / `disable` / `toggle` (`.disabled` suffix), `Priority` / `FallbackPolicy`, field selection, `json` / `table` / `plain` rendering.
- `resman::mods::lock` — create and verify a JSON snapshot of installed mod filenames, enabled states, SHA-1 hashes and available local metadata.
- `resman::resourcepacks` (`resman-resourcepacks`) — `scan`, `scan_dir`, `info_from_file`, `Priority` / `FallbackPolicy`, field selection, `pack_format` → Minecraft mapping.
- `resman::plugins` (`resman-plugins`) — scan the plugins of a server, read `plugin.yml` or `paper-plugin.yml`, toggle with `.disabled`.
- `resman::shaders` (`resman-shaders`) — scan ZIP and folder shader packs, inspect local information, toggle with `.disabled`, and optionally query Modrinth by ZIP hash when `modrinth` is enabled.
- `resman::worlds` (`resman-worlds`) — list the worlds of a game directory, back them up as ZIP archives and restore them. See [resman::worlds](../extra/resman-worlds.md).
- Mods and resource packs extract icons into the OS cache directory. All three modules support local metadata and optional Modrinth metadata when the `modrinth` feature is enabled.

### `fabric`

Fabric Loader version listing and installation. Implies `core`.

- `rmlib::extra::fabric::fetch_list` — list Fabric Loader versions for a given Minecraft version.
- `rmlib::extra::fabric::install` — soft-install the base version, write the Fabric profile JSON, and download Fabric libraries.

### `quilt`

Quilt Loader version listing and installation. Implies `core`.

- `rmlib::extra::quilt::fetch_list` — list Quilt Loader versions for a given Minecraft version.
- `rmlib::extra::quilt::latest` — the newest stable one of a list.
- `rmlib::extra::quilt::install` — soft-install the base version, write the Quilt profile JSON, and download Quilt libraries.

### `neoforge`

NeoForge version listing and installation. Implies `core`.

- `rmlib::extra::neoforge::fetch_list` — list NeoForge versions matching a Minecraft version.
- `rmlib::extra::neoforge::install` — soft-install the base version, download the NeoForge installer, run it, and move libraries and the version JSON into place.

### `forge`

Forge version listing and installation, for Minecraft 1.6 and newer. Implies `core`.

- `rmlib::extra::forge::fetch_list` — list Forge versions for a Minecraft version.
- `rmlib::extra::forge::install` — soft-install the base version, read the Forge installer, download the libraries, and run its steps for 1.13 and newer.

## `ffi`

Turns on `rmlib::ffi` and the C ABI exports (`rmlib_*`). Does **not** imply any area feature — the exports are gated individually:

- Core exports under `#[cfg(feature = "core")]`.
- `rmlib_fabric_*` under `#[cfg(feature = "fabric")]`.
- `rmlib_quilt_*` under `#[cfg(feature = "quilt")]`.
- `rmlib_neoforge_*` under `#[cfg(feature = "neoforge")]`.
- `rmlib_forge_*` under `#[cfg(feature = "forge")]`.
- `rmlib_ely_*` under `#[cfg(feature = "ely")]`.

The crate always sets `crate-type = ["rlib", "cdylib"]`, so `librmlib.so` / `.dylib` / `.dll` is produced on every `cargo build`. Without `ffi` it is an empty `.so` — no exported symbols. With `ffi` it contains the exports.

## Cross-feature interaction

- The launch flags `ely: bool` and `betafix: bool` in `core::run` are **runtime flags**, not a compile-time dependency on `extra::ely`. You can build with only `core` and still pass `ely: true` — the launcher will inject `-javaagent:authlib-injector.jar=ely.by` if the JAR exists.
- `available_modules()` reports the enabled areas (`core`, `ely`, `fabric`, `quilt`, `neoforge`, `forge`, `profiles`, `modrinth`, `curseforge`, `instances`, `resman`, `resman-mods`, `resman-resourcepacks`, `resman-plugins`, `resman-shaders`, `resman-worlds`, `resman-screenshots`, `resman-servers`, `server`, `discord`, `ingame`) — see [Core API](../lib.md).
- `ffi` exports for an area are gated with that area's feature. Building `--features "core ffi"` produces a `.so` without `rmlib_fabric_*` / `rmlib_quilt_*` / `rmlib_neoforge_*` / `rmlib_forge_*` / `rmlib_ely_*`.

## Inter-feature conflicts

There are none: area features are additive, and `ffi` can be combined with any subset.

## Recommended feature sets

| Use case | Features |
|---|---|
| Library for a custom launcher (vanilla only) | `core` |
| Launcher with mod loaders | `core`, `fabric`, `quilt`, `neoforge`, `forge` |
| Launcher with Ely.by auth | `core`, `ely` |
| Launcher with saved account profiles | `core`, `profiles` |
| Full featured launcher | `core`, `ely`, `fabric`, `quilt`, `neoforge`, `forge`, `profiles`, `modrinth`, `curseforge`, `instances`, `resman`, `resman-mods`, `resman-resourcepacks`, `resman-plugins`, `resman-shaders`, `resman-worlds`, `resman-screenshots`, `resman-servers`, `server`, `discord`, `ingame` (default) |
| Shared library for other languages (vanilla only) | `core`, `ffi` |
| Shared library for other languages (full) | `core`, `ely`, `fabric`, `quilt`, `neoforge`, `forge`, `profiles`, `modrinth`, `curseforge`, `instances`, `resman`, `resman-mods`, `resman-resourcepacks`, `resman-plugins`, `resman-shaders`, `resman-worlds`, `resman-screenshots`, `resman-servers`, `server`, `discord`, `ingame`, `ffi` |

## See also

- [Installation](installation.md)
- [Core API](../lib.md)
- [FFI overview](../ffi/index.md)
