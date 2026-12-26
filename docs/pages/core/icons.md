# core::icons

Icons of instances and servers: PNG files in the `icons` directory of the rml configuration directory, named by their file stem. rmlib ships none; `rml` installs its standard ones on `rml init`.

- Linux / macOS: `~/.config/rml/icons`
- Windows: `%APPDATA%\rml\icons`

An icon named `grass` is `icons/grass.png`. Names are the file stems of `*.png` files, so `my icon` is valid and `a/b` or `.hidden` are not.

## Enable

```toml
[dependencies]
rmlib = { git = "https://github.com/musdev13/rmlib", default-features = false, features = ["core"] }
```

```rust
use rmlib::core::icons::{self, UNKNOWN, icons_dir, is_icon_name, names, find, resolve};
```

## `UNKNOWN`

```rust
pub const UNKNOWN: &str = "unknown";
```

The icon of what has none of its own. `resolve` falls back to it.

## `icons_dir`

```rust
pub fn icons_dir() -> PathBuf
```

The `icons` directory of the configuration directory. It may be absent.

## `is_icon_name`

```rust
pub fn is_icon_name(name: &str) -> bool
```

Whether `name` can be the file stem of an icon: not empty, no path separators or `:`, no `..`, no leading dot, no control characters.

## `names`, `names_in`

```rust
pub fn names() -> Vec<String>
pub fn names_in(dir: &Path) -> Vec<String>
```

Sorted names of the `*.png` files of the directory. Empty if the directory is absent or unreadable. Subdirectories and names that are not [valid](#is_icon_name) are skipped.

## `find`, `find_in`

```rust
pub fn find(name: &str) -> Option<PathBuf>
pub fn find_in(dir: &Path, name: &str) -> Option<PathBuf>
```

The file of the icon `name`, if it exists. `None` for an invalid name.

## `resolve`, `resolve_in`

```rust
pub fn resolve(chosen: Option<&str>, own: Option<&Path>) -> Option<PathBuf>
pub fn resolve_in(dir: &Path, chosen: Option<&str>, own: Option<&Path>) -> Option<PathBuf>
```

The picture to show, in this order:

1. the `chosen` icon, if its file exists;
2. the file `own`, if it exists (`icon.png` of an instance, `server-icon.png` of a server);
3. the [`unknown`](#unknown) icon, if it exists.

A missing file is passed over. `None` if none of them exists. `resolve_in` takes the icon directory explicitly.

```rust
use rmlib::core::icons;

let picture = icons::resolve(Some("sword"), Some(&dir.join("icon.png")));
```
