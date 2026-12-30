# extra::modrinth

Client for the [Modrinth API v2](https://docs.modrinth.com/api/): project search, project/version metadata, user and team info, tag directories, and content installation.

This is an optional area behind the `modrinth` feature (implies `core`). It does not depend on `ely`/`fabric`/`quilt`/`neoforge`/`forge`.

!!! note "Not supported"
    - **Server plugins** are out of scope for this module.
    - Modrinth has **no server entity** in its public API — there is no server search here.

## Enable

```toml
[dependencies]
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["modrinth"] }
```

```rust
use rmlib::extra::modrinth::{
    search, SearchOptions, ProjectType, SearchIndex,
    project, version, user, tag, install, hash,
};
```

## Module layout

| Module | Purpose |
|---|---|
| `client` | HTTP client, `GET` with query, API error parsing. |
| `dto` | Response/request data types (`Project`, `Version`, `SearchResponse`, …). |
| `error` | `ModrinthError`. |
| `facets` | `FacetBuilder`, query building, pagination helpers. |
| `hash` | SHA-1 / SHA-512 computation and verification. |
| `search` | Project search. |
| `project` | Project metadata, dependencies, members. |
| `version` | Version listing, lookup by ID / hash, compatibility selection. |
| `user` | Users and team members. |
| `tag` | Categories, loaders, game versions, project types. |
| `install` | Download and install content. |

## Search

```rust
pub async fn search(options: &SearchOptions) -> Result<SearchResponse, ModrinthError>
```

`SearchOptions`:

| Field | Meaning |
|---|---|
| `query` | Free-text search string. |
| `project_type` | `ProjectType::{Mod, Modpack, Resourcepack, Shader, Datapack, World}`. |
| `game_versions` | Minecraft versions to filter by. |
| `loaders` | Mod loaders (`fabric`, `quilt`, `forge`, `neoforge`, …). |
| `categories` | Category names. |
| `client_side` / `server_side` | `SideSupport::{Required, Optional, Unsupported, Unknown}`. |
| `index` | `SearchIndex::{Relevance, Downloads, Follows, Newest, Updated}`. |
| `page` | 1-based page number (converted to `offset`). |
| `limit` | Page size, clamped to `1..=100`. |
| `offset` | Explicit offset; wins over `page`. |

Filters are assembled by `FacetBuilder` into the Modrinth `facets` format; values of the same facet key are OR-ed, different keys are AND-ed.

```rust
use rmlib::extra::modrinth::{search, SearchOptions, ProjectType, SearchIndex};

let opts = SearchOptions {
    query: Some("sodium".to_string()),
    project_type: Some(ProjectType::Mod),
    game_versions: vec!["1.21.1".to_string()],
    loaders: vec!["fabric".to_string()],
    index: Some(SearchIndex::Downloads),
    page: Some(1),
    limit: Some(20),
    ..Default::default()
};
let response = search(&opts).await?;
for hit in &response.hits {
    println!("{} — {} downloads", hit.title, hit.downloads);
}
println!("total: {}", response.total_hits);
```

`SearchResponse` carries `hits`, `offset`, `limit`, `total_hits`.

## Project metadata

```rust
pub async fn get_project(id_or_slug: &str) -> Result<Project, ModrinthError>
pub async fn get_projects(ids: &[String]) -> Result<Vec<Project>, ModrinthError>
pub async fn get_project_by_hash(hash: &str) -> Result<Project, ModrinthError>
pub async fn get_project_dependencies(project_id: &str) -> Result<Vec<Dependency>, ModrinthError>
pub async fn get_project_dependencies_filtered(project_id: &str, filters: &VersionFilters) -> Result<Vec<Dependency>, ModrinthError>
pub async fn get_project_members(project_id: &str) -> Result<Vec<ProjectMember>, ModrinthError>
```

`get_project_by_hash` resolves the hash to a version, then to the project.

`get_project_dependencies` aggregates dependencies over **all** versions of the project; `get_project_dependencies_filtered` restricts that to versions matching `VersionFilters` (`game_versions` / `loaders` / `version_type`), so you get dependencies relevant to a specific target configuration.

`Project` keeps the API fields: slug, title, description, body, categories, client/server side, downloads, followers, links (`source_url`, `issues_url`, `wiki_url`, `discord_url`, `donation_urls`), license, versions, game versions, loaders, gallery, team, status, moderator message.

`Dependency` distinguishes types via `is_required()`, `is_optional()`, `is_incompatible()`, `is_embedded()`.

## Versions

```rust
pub async fn get_version(version_id: &str) -> Result<Version, ModrinthError>
pub async fn get_versions(ids: &[String]) -> Result<Vec<Version>, ModrinthError>
pub async fn get_version_by_hash(hash: &str) -> Result<Version, ModrinthError>
pub async fn get_project_versions(project_id: &str, filters: &VersionFilters) -> Result<Vec<Version>, ModrinthError>

pub fn filter_versions(versions: &[Version], filters: &VersionFilters) -> Vec<Version>
pub fn select_compatible_version<'a>(
    versions: &'a [Version],
    game_version: Option<&str>,
    loader: Option<&str>,
    version_type: Option<VersionType>,
) -> Option<&'a Version>
```

`VersionFilters`:

| Field | Meaning |
|---|---|
| `game_versions` | Filter by Minecraft versions. |
| `loaders` | Filter by loaders. |
| `version_type` | `VersionType::{Release, Beta, Alpha}`. |

`Version` exposes `primary_file()`, `is_release()`, `is_beta()`, `is_alpha()`, `supports_game_version()`, `supports_loader()`. The version type is separate from compatibility (game versions / loaders).

```rust
use rmlib::extra::modrinth::{version, VersionFilters, VersionType};

let filters = VersionFilters {
    game_versions: Some(vec!["1.21.1".to_string()]),
    loaders: Some(vec!["fabric".to_string()]),
    version_type: Some(VersionType::Release),
};
let versions = version::get_project_versions("sodium", &filters).await?;
if let Some(v) = version::select_compatible_version(&versions, Some("1.21.1"), Some("fabric"), Some(VersionType::Release)) {
    println!("use version {}", v.version_number);
}
```

`versions_from_hashes(&[sha1])` identifies many files at once, and `latest_versions_from_hashes(&[sha1], &loaders, &game_versions, &channels)` returns the newest fitting version of each file's project (the bulk `version_files` endpoints).

The environment variable `RML_MODRINTH_API` sends API requests to another server instead of `API_BASE`, for tests and proxies. Do not set it to a server you do not trust: it decides which files get installed.

### Quilt

Quilt runs most Fabric mods. `compatible_loaders("quilt")` gives `["quilt", "fabric"]`, and only the loader itself for the others; `fallback_loaders` leaves out the loader itself. `prefer_loader(&versions, chosen, "quilt")` returns the Quilt build of the chosen release if there is one, else `chosen`. `replaces(Some("quilt"), installed, wanted)` tells whether a project does for another: Quilted Fabric API contains Fabric API.

## Users, teams, tags

```rust
pub async fn get_user(id_or_username: &str) -> Result<User, ModrinthError>
pub async fn get_user_projects(user_id: &str) -> Result<Vec<Project>, ModrinthError>
pub async fn get_team_members(team_id: &str) -> Result<Vec<TeamMember>, ModrinthError>

pub async fn get_categories() -> Result<Vec<Category>, ModrinthError>
pub async fn get_loaders() -> Result<Vec<Loader>, ModrinthError>
pub async fn get_game_versions() -> Result<Vec<GameVersion>, ModrinthError>
pub async fn get_project_types() -> Result<Vec<String>, ModrinthError>
```

`email`, `auth_providers`, `email_verified`, `has_password` and `has_totp` of `User` are `None`: Modrinth tells them only to the user themselves.

## Hashes

```rust
pub fn sha1_file(path: &Path) -> Result<String, ModrinthError>
pub fn sha512_file(path: &Path) -> Result<String, ModrinthError>
pub fn sha1_bytes(bytes: &[u8]) -> String
pub fn sha512_bytes(bytes: &[u8]) -> String
pub fn verify_sha1(path: &Path, expected: &str) -> Result<(), ModrinthError>
pub fn verify_sha512(path: &Path, expected: &str) -> Result<(), ModrinthError>
```

A mismatch returns `ModrinthError::HashMismatch { expected, actual }`.

## Installation

```rust
pub async fn install_project(id_or_slug: &str, params: &InstallParams) -> Result<InstallResult, ModrinthError>
pub async fn install_version(version_id: &str, params: &InstallParams) -> Result<InstallResult, ModrinthError>
pub async fn install_known(project: &Project, version: &Version, params: &InstallParams) -> Result<InstallResult, ModrinthError>
pub async fn install_from_hash(hash: &str, params: &InstallParams) -> Result<InstallResult, ModrinthError>
pub async fn install_datapack(id_or_slug: &str, world_name: &str, game_path: &Path, params: &InstallParams) -> Result<InstallResult, ModrinthError>
pub async fn install_datapack_into(id_or_slug: &str, world_dir: &Path, params: &InstallParams) -> Result<InstallResult, ModrinthError>
```

`InstallParams`:

| Field | Meaning |
|---|---|
| `game_path` | Game directory, used for automatic target resolution. |
| `install_dir` | Explicit target directory; wins over `game_path`. |
| `minecraft_version` | Filter versions by this Minecraft version. |
| `loader` | Filter versions by this loader. |
| `fallback_loaders` | Loaders whose versions are taken too, see [Quilt](#quilt). Empty by default. |
| `version_type` | `Release` / `Beta` / `Alpha`. |
| `install_required_dependencies` | Also install required dependencies (cycle-safe). |
| `overwrite` | Overwrite an existing file with the same name. |

### Automatic directories

With `game_path` and no `install_dir`:

| Content type | Directory |
|---|---|
| Mod | `<game>/mods/` |
| Resource pack | `<game>/resourcepacks/` |
| Shader | `<game>/shaderpacks/` |
| Data pack | use `install_datapack` → `<game>/saves/<world>/datapacks/` |
| Modpack | requires explicit `install_dir` |
| World | requires explicit `install_dir` |

### Version selection

If `install_project` is used, the version is chosen by `minecraft_version` + `loader` + `version_type`. When no compatible version exists, the call fails with `ModrinthError::NoCompatibleVersion` — a random version is never installed. `loader` is ignored for resource packs, which do not depend on one, and for shaders if it is `fabric`, `quilt`, `neoforge` or `forge`: theirs are others, such as `iris` and `optifine`.

### Filename conflicts

If the target file exists:

- `overwrite = true` — replace it;
- otherwise, if the existing file's SHA-1 matches the expected one, keep it;
- otherwise, a numbered name is chosen (`name (1).jar`, `name (2).jar`, …).

Downloads are verified against SHA-1 and SHA-512 from the API, then written atomically — a failed download never leaves a partial file. The files of one call, with those of the dependencies, get their names only when all of them are downloaded: if one fails, the call fails and nothing is installed.

### Timeouts and retries

API requests are limited to 30 seconds. File downloads (including `.mrpack` files) have no total time limit: connecting is limited to 10 seconds and a silent transfer to 30 seconds. Network errors, hash mismatches, `408`, `429` and `5xx` responses are retried up to 3 times with growing pauses (`Retry-After` is honoured, up to 30 seconds). Other `4xx` responses are not retried, and a URL that returns wrong content is retried only once. For `.mrpack` entries every URL in `downloads` is tried.

### `download_to_sha512`

```rust
pub async fn download_to_sha512(url: &str, path: &Path, expected: &str) -> Result<(), ModrinthError>
```

Downloads one file with the rules above. `path` is replaced only by a complete file whose SHA-512 matches.

```rust
use rmlib::extra::modrinth::{install, InstallParams};
use rmlib::extra::modrinth::dto::VersionType;

let params = InstallParams {
    game_path: Some("./game".into()),
    minecraft_version: Some("1.21.1".to_string()),
    loader: Some("fabric".to_string()),
    version_type: Some(VersionType::Release),
    install_required_dependencies: true,
    ..Default::default()
};
let result = install::install_project("sodium", &params).await?;
for f in result.installed {
    println!("{} ({} bytes)", f.path.display(), f.bytes);
}
for s in result.skipped {
    println!("skipped dependency {} ({})", s.project_id, s.reason.as_str());
}
```

### Data packs

```rust
use rmlib::extra::modrinth::install::install_datapack;

let result = install_datapack("terralith", "MyWorld", std::path::Path::new("./game"), &params).await?;
```

Modrinth lists data packs as projects of type `mod` with `datapack` among their loaders. Only versions with that loader are considered, so a project that also ships Fabric or NeoForge jars installs its data pack; `loader` in `InstallParams` is ignored. A project without a data pack is rejected with `UnsupportedContentType`.

Required dependencies of a data pack are not installed: with `install_required_dependencies` they are listed in `skipped`. The other install functions reject a version that is only a data pack, unless `install_dir` is set: it would not work in `mods/`.

The world directory must already exist; the module does not create a fake save. An invalid world name (empty, `.`, `..`, containing `/` or `\`) is rejected.

### Dependencies

`install_required_dependencies` walks the version dependencies, installs required ones that have a compatible version, and avoids cycles via a visited-project set.

Required dependencies that could **not** be installed are reported in `InstallResult.skipped` instead of being dropped silently:

```rust
pub struct SkippedDependency {
    pub project_id: String,
    pub reason: SkipReason,
}

pub enum SkipReason {
    ProjectUnresolved,
    NoCompatibleVersion,
    UnsupportedContentType,
}
```

- `ProjectUnresolved` — Modrinth does not know the dependency project. If it does not answer, the call fails. If the dependency names only a version, `project_id` is the id of that version.
- `NoCompatibleVersion` — no version matches `minecraft_version` / `loader` / `version_type`.
- `UnsupportedContentType` — the content type cannot be installed automatically (e.g. modpack/world) or differs from the parent.

With `loader` `quilt`, Fabric API is not installed where Quilted Fabric API is installed or among the dependencies.

Only **required** dependencies are installed; optional, incompatible and embedded ones are ignored.

### `InstallResult`

```rust
pub struct InstallResult {
    pub source: InstallSource,
    pub project_type: Option<ProjectType>,
    pub installed: Vec<InstalledFile>,
    pub skipped: Vec<SkippedDependency>,
}
```

`skipped` is empty unless `install_required_dependencies` was set. It is omitted gracefully when absent in older JSON (`#[serde(default)]`).

## Error type

```rust
pub enum ModrinthError {
    Http(reqwest::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
    Config(musutils::fs::config::ConfigError),
    Status { code: u16, body: String },
    Api { code: String, description: String },
    InvalidResponse(String),
    NotFound(String),
    RateLimited { retry_after: Option<u64> },
    HashMismatch { expected: String, actual: String },
    UnsupportedContentType(String),
    NoCompatibleVersion(String),
    DependencyCycle(String),
    InvalidArgument(String),
}
```

HTTP 4xx/5xx are converted from Modrinth's JSON error body into `Api { code, description }`; `404` also surfaces as `NotFound` for direct lookups, with what was asked for if the answer is empty; `429` maps to `RateLimited`.

## Limitations

- Plugins and servers are not supported.
- `modpack` / `world` installs require an explicit `install_dir`.
- Network calls are not covered by the default test suite; tests cover query building, pagination, DTO deserialization, hash checks and install-path logic.

## See also

- [CurseForge](curseforge.md)
- [Config](../core/config.md)
- [Fabric](fabric.md) / [Quilt](quilt.md) / [NeoForge](neoforge.md) / [Forge](forge.md)
- [FFI — Modrinth](../ffi/modrinth.md)
## Modrinth modpacks

`install_mrpack(archive, game_dir)` reads a `.mrpack` manifest, downloads supported client files, verifies the declared SHA-1, SHA-256 and SHA-512 hashes, copies the configured overrides directory and then `client-overrides` on top of it. All paths are validated against traversal before anything is downloaded, and a pack listing the same path twice (ignoring ASCII case) is rejected. Up to 8 files are downloaded at a time and streamed to disk; the returned paths follow the manifest order, then the overrides. A failure stops the remaining downloads; files already completed stay. The matching CLI command is `rml modrinth install-mrpack`.

`install_mrpack_with(archive, game_dir, on_progress)` also reports `(done, total)` downloads. `read_mrpack_info(archive)` returns the pack `name`, `version_id` and `dependencies` without downloading anything. A `modrinth.index.json` over 8 MiB is rejected.

`read_mrpack_files(archive)` lists what the pack downloads for the client, in the manifest order, also without downloading anything. Each `MrpackFile` has the `path` inside the game directory, the `downloads` URLs, `size`, `sha1`, `sha256`, `sha512` and `optional`. Files inside the archive (the overrides) are not listed. A pack whose file list cannot be installed gives the same error here.

`install_mrpack_without(archive, game_dir, &skip, on_progress)` leaves out the optional files whose `path` is in `skip`: they are not downloaded. A path that is not in the pack, or not optional, is an error before anything is downloaded. Dependencies between mods are not checked: another mod of the pack may need the one left out.

```rust
use rmlib::extra::modrinth::{install_mrpack_without, read_mrpack_files};

let skip: Vec<String> = read_mrpack_files(&archive)?
    .into_iter()
    .filter(|file| file.optional && !chosen.contains(&file.path))
    .map(|file| file.path)
    .collect();
install_mrpack_without(&archive, &game_dir, &skip, |_, _| {}).await?;
```
