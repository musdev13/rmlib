# extra::resman::screenshots

Feature `resman-screenshots` (on by default; `instances` is not needed). The screenshots of a game directory. Nothing is printed.

```rust
use rmlib::extra::instances::Instances;
use rmlib::extra::resman::screenshots::Screenshots;

let instance = Instances::load()?.get("fun")?;
let screenshots = Screenshots::of(&instance);
if let Some(newest) = screenshots.list()?.first() {
    screenshots.remove(&[&newest.name])?;
}
```

| Item | Notes |
|---|---|
| `Screenshots::at(game_dir)`, `Screenshots::of(&instance)` | `of` needs `instances` |
| `dir()` | `<game dir>/screenshots` |
| `list()` | PNG and JPEG regular files (by extension), newest first: `Screenshot` has `name`, `path`, `size`, `modified`. Empty without the directory |
| `find(name)` | One of them |
| `remove(names)` | Deletes for good. All names are checked before anything is deleted |

A name is a plain file name with a `png`, `jpg` or `jpeg` extension: separators and `..` are `ScreenshotError::InvalidName`. Links, directories and special files are not listed and are `ScreenshotError::NotRegular`. A `screenshots` directory that is itself a link is followed.

Errors are the `ScreenshotError` enum.
