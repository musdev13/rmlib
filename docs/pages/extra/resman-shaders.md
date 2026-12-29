# `resman::shaders`

Feature: `resman-shaders` (implies `resman` → `core`). Local information and management are available without Modrinth; Modrinth lookup requires the `modrinth` feature.

The module scans ZIP files and directories in `<game>/shaderpacks`. Directory sizes are the sum of their files. `enable`, `disable`, and `toggle` rename either kind of entry with the `.disabled` suffix.

```rust
use std::path::Path;
use rmlib::extra::resman::shaders;

let entries = shaders::scan(Path::new("./game"))?;
let priority = shaders::Priority::parse("modrinth,local")?;
let info = shaders::info_priority(&entries[0].path, &priority, &Default::default()).await?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

`Priority` accepts `local` and `modrinth`; the default is local only. Modrinth lookup uses the ZIP file hash. Folder entries use local information. `FallbackPolicy::Skip` omits entries that no source resolves; the default returns local file information. If Modrinth is the only source and does not answer, `ShaderError::Modrinth` is returned.

`ShaderInfo` contains `path`, `filename`, `enabled`, `size`, and optional Modrinth `id` and `description`.

To upgrade the shaders of an instance from Modrinth, see [snapshots and upgrades](instances-snapshots.md#resource-packs-and-shaders).

## Adding and removing files

`shaders::add(source, dir)` copies a `.zip` into a shader pack directory, like [`mods::add`](resman-mods.md). `shaders::remove(path)` deletes a `.zip` or `.zip.disabled` file; links and unpacked directories are refused.
