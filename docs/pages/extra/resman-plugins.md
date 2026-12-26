# `resman::plugins`

Feature: `resman-plugins` (implies `resman` → `core`). The plugins of a Paper, Folia or Purpur server: the `.jar` and `.jar.disabled` files of its `plugins` directory. Needs no network and no `server` feature.

```rust
use std::path::Path;
use rmlib::extra::resman::plugins;

let dir = plugins::plugins_dir(Path::new("./server"));
for plugin in plugins::scan_dir(&dir)? {
    println!("{} {}", plugin.name, plugin.version.unwrap_or_default());
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

| Function | Notes |
|---|---|
| `scan_dir(dir)` | A missing directory is empty |
| `info_from_file(jar)` | Reads `plugin.yml`, else `paper-plugin.yml`. A jar that cannot be read is named after its file |
| `enable`, `disable`, `toggle` | Rename with the `.disabled` suffix |

`PluginInfo` has `path`, `file`, `enabled`, `name`, `version`, `description`, `authors`, `website`, `api_version`, `depend`, `soft_depend` and `folia_supported`.

The YAML is read by a small parser that knows top-level values and lists, which is what these files consist of. Installing and upgrading from Modrinth is part of [servers](server.md#mods-and-plugins).

## Adding files

`plugins::add(source, dir)` copies a `.jar` into the plugins of a server, like [`mods::add`](resman-mods.md).
