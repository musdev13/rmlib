# extra::instances

Feature `instances` (on by default; implies `profiles`).

An instance is a directory `<instances_path>/<name>` that is the game directory and holds `rml.json`, the [`InstanceConfig`](profiles.md) format. Versions, assets, libraries and Java are shared between instances.

```rust
use rmlib::extra::instances::{Instances, LaunchOutput, PlayOptions, launch};
use rmlib::extra::profiles::InstanceConfig;

let instances = Instances::load()?;
let config = InstanceConfig {
    version_id: Some("1.21.1".into()),
    fabric: Some("latest".into()),
    ..Default::default()
};
instances.create("fun", &config)?;

let prepared = instances
    .prepare("fun", &PlayOptions::default(), |event| eprintln!("{event:?}"))
    .await?;
let status = launch(&prepared, None, |output| {
    if let LaunchOutput::Line(line) = output {
        println!("{}", line.text);
    }
})
.await?;
```

## Managing

| Method | Notes |
|---|---|
| `Instances::load()` / `Instances::at(root)` | Configured directory, or an explicit one |
| `names()`, `get(name)`, `dir(name)` | Only directories with an `rml.json` are listed |
| `create(name, config)` | Built aside and renamed: all or nothing |
| `save(&instance)` | Keys of `rml.json` that rmlib does not know are kept |
| `clone_instance(src, dst)` | All or nothing. Links are copied as links; links into the source are redirected into the copy |
| `rename(name, new)` | The directory moves with playtime, snapshots and all. Paths of the settings that lead into it follow and shortcuts are renewed (`RenameReport`). Refuses a taken name and, with `InstanceError::Running`, a running game |
| `delete(name)` | Refuses a directory without `rml.json`; never follows links |
| `import_mrpack(archive, name, on_progress)` | Features `modrinth` and, per pack, `fabric` / `quilt` / `neoforge` / `forge` |
| `import_mrpack_without(archive, name, skip, on_progress)` | The same without some [optional files](modrinth.md#modrinth-modpacks) of the pack |
| `import_curseforge(client, archive, name, downloads, on_progress)` | The same for a [modpack of CurseForge](instances-snapshots.md#modpacks-of-curseforge). Feature `curseforge` too |
| `preview_mrpack(archive)`, `preview_curseforge(client, archive, downloads)`, `preview_prism(source)` | `ImportPreview` of what an import would make: name, Minecraft version, loader, files and `skipped`. Writes and downloads nothing |

`validate_name` rejects separators, `..`, a leading dot, dash or space, a trailing dot or space, control characters, characters and names reserved by Windows, and names over 64 characters. Names differing only in case collide. `sanitize_name` turns any text into a valid name.

## `rml.json`

The `InstanceConfig` fields are all optional in the file; `game_path` is ignored, because the instance is the game directory. An imported modpack is recorded under `"pack": {"name": …, "version": …}`, and its files in `rml-pack.json`, see [updating a modpack](instances-snapshots.md#updating-and-repairing-a-modpack).

A `fabric`, `quilt`, `neoforge` or `forge` value of `"latest"` is resolved on the first launch and replaced with the chosen release; for Quilt that is the newest one that is not a beta. An instance has one mod loader: `Instance::loader()` returns it as `Loader`, and more than one is an error.

Export, Prism import, wrappers, shortcuts, playtime and cleaning are in [sharing and upkeep](instances-tools.md).

## Launching

`prepare` does, in this order:

1. Loads the account. With `profile: true` a missing profile is `InstanceError::ProfileMissing`; it never falls back to offline play.
2. Installs what is absent: the version (and the versions it inherits from), the loader, and Java unless `java` is set or a fitting one is found. Presence is checked, not hashes — use `verify_installation` for that. With everything installed and a fresh token no network is used.
3. Returns `PreparedLaunch` with `LaunchOptions` and `LaunchExtras`.

`PlayOptions::overrides` is an `InstanceConfig` for one launch: what it sets wins over `rml.json` and is never written there. A loader replaces the other loader of the instance, and `game_path` is `InstanceError::InvalidSettings`. `uuid`, `token` and `xuid` win over the profile. A `latest` loader is saved only if `rml.json` asks for it and the version is the instance's own.

`PlayOptions::version_json` and `client_jar` are [files given directly](../core/run/command.md#files-given-directly) for one launch. The version of the instance is installed as usual and still names the natives and the loader; the Java the given JSON asks for is installed too.

`PlayOptions::offline` skips the token refresh and every installation. A missing version or loader is then `InstanceError::NotInstalled`; other missing files are reported with `PlayEvent::MissingFiles`. A missing [log configuration against Log4Shell](../core/run/command.md#prepare_log_config), which 1.7–1.16.5 need, is `InstanceError::Launch`.

`launch` runs the game and writes its output to `<instance>/logs/rml-latest.log` (and to an extra file if given), with the access token masked. The same lines are passed to the callback unchanged.

If `rml.json` has `world_backup_keep`, `launch` first backs up the changed [worlds](resman-worlds.md) and reports each with `LaunchOutput::WorldBackedUp`; a failure is `InstanceError::WorldBackup` and the game is not started. This needs the feature `resman-worlds`; without it, an instance with the setting gives `InstanceError::InvalidSettings`. When the game exits with a failure, a line `[rml] game process exited with status: …` is added to the log files, for [crash analysis](instances-crash.md).

`launch_stoppable` is `launch` with a `tokio::sync::mpsc` receiver of `Stop::Terminate` (`SIGTERM` to the game; on Windows its window is closed) and `Stop::Kill`. It still waits for the game and records the playtime exactly; a stop sent before the game starts gives `InstanceError::Stopped`. A launcher should handle its signals this way, as `rml run` does: one that dies of them loses the time since the last save.

Errors are the `InstanceError` enum. `prepare` and `launch` write nothing to stdout: progress arrives as events, Java installer messages go to stderr, and the output of the NeoForge and Forge installers is captured, with its last lines in the error if it fails. When passing the result to `build_command_with`, set `logs` to `true` to keep it that way.

## Icon

The chosen icon is stored as `icon` in `rml.json`; the names are those of [`core::icons`](../core/icons.md).

| Method | Notes |
|---|---|
| `icon(name)` | The name of the chosen icon, `None` if none. Its file may be gone |
| `icon_path(name)` | The picture: the chosen icon, else `icon.png` of the instance, else `unknown`; `None` if there is none. An invalid stored name counts as none |
| `set_icon(name, icon)` | Stores the choice (`None` removes it) and gives the icon to the instance's shortcuts, except on Windows. `icon` must exist in `icons_dir()`, else `InvalidSettings` and nothing is saved |

`set_icon` returns an `IconChange`: `shortcuts` lists the shortcuts whose icon was changed, and `shortcut_error` (a `ShortcutError`) says why one still has the old icon. The choice is stored in that case too.

## Snapshots and upgrades

See [snapshots and upgrades](instances-snapshots.md).
