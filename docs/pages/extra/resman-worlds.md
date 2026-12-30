# extra::resman::worlds

Feature `resman-worlds` (on by default; `instances` is not needed). Zip backups of the worlds in a game directory, and restoring them. Nothing is printed.

```rust
use rmlib::extra::instances::Instances;
use rmlib::extra::resman::worlds::{BackupOptions, RestoreOptions, Worlds};

let instance = Instances::load()?.get("fun")?;
let worlds = Worlds::of(&instance);
let backup = worlds.backup("New World", &BackupOptions::default())?;
worlds.rotate("New World", 5, None)?;

let mut options = RestoreOptions::default();
options.backup = Some(backup.id);
options.replace = true;
worlds.restore("New World", &options)?;
```

Archives are `<game dir>/rml-backups/worlds/<world>/<id>.zip`, with the world under `world/` and a manifest `rml-backup.json`. The id is `YYYYMMDD-HHMMSS` in UTC, with a suffix if taken.

| Item | Notes |
|---|---|
| `Worlds::at(game_dir)`, `Worlds::of(&instance)`, `Worlds::server(dir)` | `of` needs `instances`; in a server directory the worlds are not in `saves` |
| `names()`, `list()` | Folders in `saves` with a `level.dat`; `list` adds `WorldInfo`: size, time, lock, backup count |
| `opened()` | Folder of the world that a running game has open, the one opened last if there are several |
| `backups(world)`, `backed_up_names()`, `backup_dir(world)` | Newest first. Only archives whose manifest names this world |
| `backup(world, &BackupOptions)` | Streamed to a temporary file, verified, then renamed without overwriting. `session.lock` is left out; links and special files are listed in `BackupInfo::skipped` |
| `backup_if_changed(world, &options)` | `None` if the newest readable backup holds the same names, sizes and modification times |
| `rotate(world, keep, reason)` | Deletes all but the `keep` (at least 1) newest, optionally only those of one `BackupReason` |
| `remove_older(world, age, reason)` | Deletes the backups older than `age`, also the last one, optionally only those of one `BackupReason`. Nothing does this by itself: a player may not have seen the world since |
| `find_backup(world, id)`, `restore(world, &RestoreOptions)` | See below |
| `backup_with_cancel`, `backup_if_changed_with_cancel`, `restore_with_cancel` | The same with a `CancellationToken` and a function that gets a `WorldProgress`. See below |

`BackupReason` is `Manual`, `Launch` (before a launch or a server start), `Restore` (made by a restore) or `Update` (before a server changed its version or an instance its modpack). `BackupOptions::force` allows a world that is open or changing. It still fails with `Changed` if a file disappears or gets another size while it is copied.

**In use.** `session.lock` is tested for the lock Java takes (`fcntl` on Unix, `LockFileEx` on Windows). Game versions that do not lock it cannot be detected.

**Space.** `backup` does not estimate the free space it needs: the archive is smaller than the world by an unknown amount, so only a write that fails is an error, and no partial backup stays. `restore` needs free space for the unpacked world; if there is less, nothing is written, see [disk space](../core/version-install.md#disk-space).

**Restore.** `restore` verifies and unpacks the archive into a temporary folder in `saves`, refusing unsafe paths, links, sizes that differ from the declared ones, more than 1,000,000 entries or 256 GiB. An existing world needs `replace` (else `WorldError::Exists`), is backed up, and is swapped with two renames; if the second fails it is moved back. A world folder that is a link is `WorldError::Symlink`. `as_name` restores under another name.

**Server worlds.** `Worlds::server(dir)` also backs up and restores the Nether and End beside the world (`<world>_nether`, `<world>_the_end`), as made by Paper, Folia and Purpur up to Minecraft 1.21.11. `Restored::untouched` lists the folders beside the world that the backup knows nothing of, because an older version made them; they are left as they were.

**Interrupted operations.** `Worlds::recover()` returns a `Recovery`: a world that a killed restore had moved to `saves/.rml-old-*` returns to its name (`restored`), stale `.partial-*` archives and `.rml-restore-*` copies are deleted (`removed`), and a replaced world that no backup holds is left alone (`kept`). Running operations hold a shared lock (`saves/.rml-lock`, `rml-backups/worlds/.lock`), so their files are not touched. `recover` is not called by the other methods: call it before them. [`launch`](instances.md#launching) calls it and reports with `LaunchOutput::WorldsRecovered`.

**Linked `saves`.** A `saves` directory that is a symbolic link is followed on purpose.

**Setting.** `Instances::world_backup_keep(name)` and `set_world_backup_keep(name, keep)` store `world_backup_keep` in `rml.json` (feature `instances`); [`launch`](instances.md#launching) follows it. A build with `instances` but without `resman-worlds` refuses to prepare or launch an instance that has it set.

**Progress.** The functions with `_with_cancel` tell how far they are and can be cancelled:

```rust
use rmlib::core::cancellation::CancellationToken;

let token = CancellationToken::new(); // `token.cancel()` from another thread cancels it
let backup = worlds.backup_with_cancel("New World", &BackupOptions::default(), &token, |p| {
    println!("{}%", p.percent());
})?;
```

`WorldProgress` has `done` and `total` in bytes. A backup reads the world and then its archive, so `total` is twice the size of the world. A restore that replaces a world counts the backup of that world too. The function is called at most about a thousand times, on the same thread.

After `cancel()` the result is `WorldError::Cancelled` and nothing is changed: the partial files are removed. A restore cannot be cancelled any more once it has begun to replace the world.

Errors are the `WorldError` enum.

## Import

`Worlds::import(source, name)` copies the world in a folder or a zip file, a backup too, into `saves`. No world is replaced: a `name` that is taken gives `Exists`, and without a name the next free one is used, as `name (2)`. What is no world gives `NotAWorld`; links and unsafe paths in a zip are refused, and links in a folder are left out and listed in `skipped`.
