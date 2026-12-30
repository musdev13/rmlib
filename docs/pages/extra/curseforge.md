# extra::curseforge

Client for the [CurseForge API](https://docs.curseforge.com): search, project and file metadata, downloads and installation of content.

Feature `curseforge` (on by default; implies `core`). Together with `modrinth` and `instances` it also makes instances from [modpacks of CurseForge](instances-snapshots.md#modpacks-of-curseforge) and [upgrades mods](instances-snapshots.md#mods-of-curseforge) that Modrinth does not have.

## The API key

Every request needs a key, and the library has none: the launcher passes its own.

```rust
use rmlib::extra::curseforge::CurseForge;

let client = CurseForge::new(&key)?;
```

A key belongs to one launcher and is given out at [console.curseforge.com](https://console.curseforge.com). The library:

- sends it only to `api.curseforge.com` and `edge.forgecdn.net`, over HTTPS, and checks this again at every redirect;
- never stores or logs it: neither `Debug` of the client nor an error shows it;
- removes the variable `CURSEFORGE_API_KEY` (`KEY_VARIABLE`) from the environment of the games and servers it starts, so that their mods and plugins cannot read it. The library itself does not read the variable.

The terms of the API do not allow keeping its answers. The library holds them in memory; to the disk go only the files, their hashes and what a modpack contains itself.

## Search

```rust
use rmlib::extra::curseforge::{ProjectClass, SearchOptions, SearchSort};

let mut options = SearchOptions::default();
options.query = Some("sodium".into());
options.class = Some(ProjectClass::Mod);
options.game_versions = vec!["1.21.1".into()];
options.loaders = vec!["fabric".into()];
options.sort = Some(SearchSort::Downloads);
let found = client.search(&options).await?;
for project in &found.hits {
    println!("{} — {} downloads", project.name, project.download_count);
}
```

| `SearchOptions` field | Meaning |
|---|---|
| `query` | Free text |
| `class` | `ProjectClass::{Mod, Modpack, Resourcepack, Shader, Datapack, World, Plugin}` |
| `game_versions` | Up to 4 Minecraft versions; one of them is enough |
| `loaders` | Up to 5 names of `LOADERS`. CurseForge takes them only together with `game_versions` |
| `categories` | Up to 10 numbers from `client.categories(class)` |
| `sort` | `SearchSort::{Relevance, Popularity, Downloads, Updated, Newest, Rating, Name, Author}` |
| `page`, `limit` | From 1; up to 50 (`MAX_PAGE_SIZE`) on a page |

CurseForge shows only the first 10,000 results (`MAX_RESULTS`), also when `total_hits` is larger. A page beyond them is `InvalidArgument`, without a request.

## Projects and files

The API calls everything a mod; here it is a `Project` with a `class()`, and its releases are `ProjectFile`s. Both have numbers for ids.

| Method | Notes |
|---|---|
| `project(id)`, `projects(&ids)` | The second one asks for many at once; those that are not there are left out |
| `find_project(id_or_slug, class)` | By the number or the name in the address. Projects of different types can share a name: without `class` a mod wins |
| `description(id)`, `changelog(project, file)` | HTML written by the author. Clean it before showing it |
| `file(project, file)`, `files(&ids)` | The second one takes files of any projects at once |
| `project_files(project, &filters)` | All that fit, newest first |
| `newest_files(&projects, &filters)` | The newest fitting file of each project, as a map by its number |
| `files_by_fingerprints(&prints)` | Which files these are, see [fingerprints](#fingerprints) |

`FileFilters` has `game_version`, `loaders` (one is enough; `newest_files` prefers the first) and `channel`, the least stable `ReleaseType` to take (default `Alpha`, so all fit). Files that were removed, are sold or are packs for servers are left out. Old files that name no loader count as files for Forge.

`ProjectFile` has `sha1()`, `channel()`, `loaders()` and `minecraft_versions()`; `Dependency` has `is_required()`, `is_incompatible()` and `as_str()`.

## Files for a browser

An author can forbid launchers to download a project. Then `Project::download_url(&file)` is `None`, and the library does not look for another way: it returns a `BlockedFile` with the `title`, `file_name`, `sha1`, `size` and the `page` to open in a browser.

```rust
use rmlib::extra::curseforge::{downloads_dir, find_downloaded};

for file in &result.blocked {
    println!("{}: {}", file.file_name, file.page);
}
// After the player has downloaded them
let paths = find_downloaded(&downloads_dir(), &result.blocked)?;
```

`find_downloaded` recognizes the files by size and SHA-1, whatever their names are, and returns a path or `None` for each. It looks in the folder itself, not deeper, and only reads. `downloads_dir()` is the downloads folder of the system. The functions that take a `downloads` folder do this by themselves and copy what they find; without it no folder is read.

## Installation

```rust
use rmlib::extra::curseforge::{InstallParams, ProjectClass};

let project = client.find_project("jei", Some(ProjectClass::Mod)).await?;
let mut params = InstallParams::default();
params.game_path = Some("./game".into());
params.minecraft_version = Some("1.21.1".into());
params.loaders = vec!["neoforge".into()];
params.install_required_dependencies = true;
let result = client.install(&project, None, &params).await?;
```

The second argument is the number of a file; `None` takes the newest that fits. `install_file(&project, file, &params)` takes a `ProjectFile` that you have already, and does not ask for it again.

| `InstallParams` field | Meaning |
|---|---|
| `game_path` | Game directory: mods go to `mods`, resource packs to `resourcepacks`, shaders to `shaderpacks` |
| `install_dir` | Explicit directory; wins over `game_path`. Data packs, worlds, plugins and modpacks need it |
| `minecraft_version`, `loaders`, `channel` | What a file has to fit. If the newest release has a file for each of several loaders, that for the first one is taken: for Quilt pass `quilt` and `fabric` |
| `install_required_dependencies` | Also install required dependencies |
| `overwrite` | Replace another file with the same name. Off, the new one gets a number: `name (1).jar` |
| `downloads` | Where to look for [files for a browser](#files-for-a-browser) |

`InstallResult` has `installed`, `blocked` and `skipped` dependencies with a reason. Each file is checked by its SHA-1 and appears in the directory only when all of them are downloaded: if one fails, nothing is installed. The `blocked` ones do not stop the others. A file name from the site that is not a plain name is an error.

For an instance use [`plan_curseforge_install`](instances-snapshots.md#mods-of-curseforge): it shows a plan and can be undone.

## Fingerprints

CurseForge finds files by a 32-bit number: MurmurHash2 with the seed 1 over the content without the bytes 9, 10, 13 and 32. `fingerprint(&bytes)` and `fingerprint_file(path)` compute it. Different files can share a number, so compare the SHA-1 of the answer too.

## Limits and errors

| `CurseForgeError` | When |
|---|---|
| `InvalidKey` | The key is empty or cannot be sent |
| `Refused` | `401` or `403`: the key is wrong or was used too much. CurseForge does not tell which |
| `RateLimited { retry_after }` | `429`, with the seconds to wait if they are known |
| `NotFound`, `Status { code, body }` | Other answers |
| `HashMismatch` | A downloaded file is not the one that was promised |
| `Blocked(file)` | One needed file is for a browser |
| `NoCompatibleFile`, `UnsupportedContentType` | Nothing fits, or it is not known where to put it |
| `Http`, `Io`, `Json`, `InvalidResponse`, `InvalidArgument` | As their names say |

An API request fails after 30 seconds of silence and is not retried. Downloads are, by the same rules as for [Modrinth](modrinth.md#timeouts-and-retries), and follow at most 10 redirects. `client.download(url, path, sha1)` downloads one file with these rules.

The environment variable `RML_CURSEFORGE_API` sends the requests to a server on this computer (`http://127.0.0.1:…` or `http://[::1]:…`) for tests. Any other address is ignored: the key would go there.

## See also

- [Modrinth](modrinth.md)
- [Snapshots and upgrades](instances-snapshots.md)
