# Instances: sharing and upkeep

Feature `instances`. Nothing here prints.

## Export

Features `instances` and `modrinth`.

```rust
use rmlib::extra::instances::{ExportOptions, Instances};

let instances = Instances::load()?;
let report = instances
    .export_mrpack("fun", "fun.mrpack".as_ref(), &ExportOptions::default())
    .await?;
```

`ExportOptions` has `version` and `include` (paths inside the instance). `ExportReport` gives `path`, the number of `linked` and `overrides` files and the `skipped` links and special files. Only mods, mod settings, resource and shader packs and `options*.txt` are read; worlds, logs, screenshots, backups, accounts and `rml.json` are refused. The stored copy of the options leaves out the `lastServer` and `soundDevice` lines. Errors are `ExportError`.

## Prism Launcher and MultiMC

`Instances::import_prism(source, name)` takes an instance directory or zip and returns `PrismImport { instance, files, skipped }`. `skipped` lists commands, environment variables, Java paths, code-loading JVM arguments, escaping links, absolute archive paths (`AbsolutePath`) and a damaged `instance.cfg` (`Settings { file, reason }`) as `Skipped` values: none of the commands or arguments is applied. Fabric, Quilt and NeoForge are taken over. Forge, two loaders and customised components give `PrismError::Unsupported` before anything is copied.

## Wrapper, variables and window size

`LaunchSettings { wrapper, env, window }` is kept in the optional `rml.json` keys of the same names.

| Function | Notes |
|---|---|
| `Instances::launch_settings(name)` | Read them |
| `Instances::set_launch_settings(name, &settings)` | Store them; other keys stay |
| `load_launch_settings(path)` | From any `rml.json` file |
| `LaunchSettings::apply(&mut extras)` | Complete [`LaunchExtras`](../core/run/command.md#launch-extras); what `extras` already says wins |

`Instances::prepare` applies them. `PlayOptions::extras.wrapper` is `None` for "as stored" and an empty list for "no wrapper".

## Shortcuts

`Instances::create_shortcut(name, launcher, desktop)` writes a desktop entry that runs `<launcher> run --instance-name <name>`, with `--instances <root>` added when the root is not the one in `paths.json`; `remove_shortcut(name)` removes it, and `delete` does so too. Files not made for the instance give `ShortcutError::Foreign`. Other systems than Linux and BSD give `ShortcutError::Unsupported`.

## Playtime

`instances::launch` records each session of a game directory that has an `rml.json`. `Instances::playtime(name)` returns `Playtime { launches, total_seconds, last_session_seconds, last_played, recent }`. `recent` tells how often it was started lately, to sort by: thousandths of a launch, each losing half its weight in a week. A session saves its time every 30 seconds; a lock tells whether its launcher lives, so a killed one is counted with what it saved.

## Cleaning

Files used by the instances of the given root and of the one in `paths.json` are kept.

```rust
use rmlib::extra::instances::{CleanDirs, CleanOptions, Instances, clean, plan_cleanup};

let (instances, dirs) = (Instances::load()?, CleanDirs::load()?);
let options = CleanOptions::default();
let preview = plan_cleanup(&instances, &dirs, &options)?;
let done = clean(&instances, &dirs, &options)?;
```

`CleanPlan` has `items` (`category`, `path`, `bytes`) and `refused` categories with reasons. `CleanOptions::versions` also removes versions and loader profiles that no instance uses. Only files in the launcher's own layout are listed, and a shared directory that seems to belong to another launcher is in `refused` (a `.minecraft` path, or another launcher's files in it or above it). Libraries need the Maven layout, natives directories the name of a Mojang version and only native libraries, asset objects the SHA-1 of their content as name, runtimes a known component name. `clean` takes an exclusive lock on `.rml-lock` in every shared directory and fails with `CleanError::Busy` while `install`, the loader and Java installers or `prepare` hold the shared one.
