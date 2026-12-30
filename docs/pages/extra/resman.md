# extra::resman

Resource manager for locally installed Minecraft content.

`resman` itself is a thin namespace: it contains no types or functions of its own. Everything is provided by its submodules, each behind its own feature:

| Submodule | Feature | Purpose |
|---|---|---|
| `resman::mods` | `resman-mods` | Scan, inspect and toggle mods. |
| `resman::resourcepacks` | `resman-resourcepacks` | Scan and inspect resource packs. |
| `resman::plugins` | `resman-plugins` | Scan, inspect and toggle the plugins of a server. |
| `resman::shaders` | `resman-shaders` | Scan, inspect and toggle ZIP or folder shader packs; Modrinth lookup is optional. |
| `resman::worlds` | `resman-worlds` | List, back up and restore the worlds of a game directory. |
| `resman::screenshots` | `resman-screenshots` | List and delete the screenshots of a game directory. |
| `resman::servers` | `resman-servers` | Read and change the multiplayer server list. |

All submodule features imply `resman`, which implies `core`. The `resman` module exists only when at least one of them is enabled.

`resman::detect(path)` tells by its content what a file or folder is: `Mod`, `Plugin`, `ServerJar`, `Modpack`, `Resourcepack`, `Shader`, `Datapack` or `World`; several if it is several, none if it is unknown.

## Enable

```toml
[dependencies]
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["resman", "resman-mods"] }
# or
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["resman", "resman-resourcepacks"] }
# or shaders
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["resman", "resman-shaders"] }
```

```rust
use rmlib::extra::resman::mods;
use rmlib::extra::resman::resourcepacks;
use rmlib::extra::resman::shaders;
```

## Layout

```text
src/extra/resman/
├── mod.rs                 # feature gates for the submodules
├── mods/                  # feature = "resman-mods"
│   ├── dto.rs             # ModInfo, ModDependency, ModLoader
│   ├── error.rs           # ModError
│   ├── fields.rs          # field selection
│   ├── format.rs          # json / table / plain rendering
│   ├── icon.rs            # icon extraction to the temp dir
│   ├── info.rs            # info_from_file, info_by_id
│   ├── info_priority.rs   # info_priority (async, priority + fallback)
│   ├── parse.rs           # JAR parsing (NeoForge → Forge → Fabric → Quilt → old Forge)
│   ├── scan.rs            # scan, scan_dir
│   ├── scan_priority.rs   # scan_priority (async)
│   ├── source.rs          # Source, Priority, FallbackPolicy, Field
│   └── toggle.rs          # enable / disable / toggle / is_enabled
├── resourcepacks/         # feature = "resman-resourcepacks"
│   └── ...
├── plugins/               # feature = "resman-plugins"
└── shaders/               # feature = "resman-shaders"
    ├── dto.rs             # ShaderInfo
    ├── info.rs            # info_from_path
    ├── info_priority.rs   # optional Modrinth lookup and fallback
    ├── scan.rs
    ├── scan_priority.rs
    ├── source.rs          # Source, Priority, FallbackPolicy
    └── toggle.rs          # enable / disable / toggle
```

The submodules are independent: each has its own source, priority, fallback and error types.

## Common behaviour

All submodules:

- Discover content from a game directory (`<game>/mods/`, `<game>/resourcepacks/`, `<game>/shaderpacks/`) or from an explicit directory.
- Treat `.disabled` suffixes as disabled content.
- Extract icons into the OS cache directory under `rml/icons/<type>/<key>.png`.
- Support a `Priority` list of information sources (`local`, `modrinth`) and a `FallbackPolicy` used when no source resolves a file.
- Mods and resource packs offer field selection and three output formats (`json`, `table`, `plain`). Shader data can be rendered as JSON, table or plain text.

See the submodule pages for the full API:

- [resman::mods](resman-mods.md)
- [resman::resourcepacks](resman-resourcepacks.md)
- [resman::plugins](resman-plugins.md)
- [resman::shaders](resman-shaders.md)
- [resman::worlds](resman-worlds.md)

## See also

- [Config](../core/config.md) — `game_path` and other paths.
- [FFI — resman::mods](../ffi/resman-mods.md)
- [FFI — resman::resourcepacks](../ffi/resman-resourcepacks.md)
- [FFI — resman::shaders](../ffi/resman-shaders.md)
