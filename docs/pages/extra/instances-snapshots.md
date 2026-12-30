# extra::instances: snapshots and upgrades

## Snapshots

Feature `instances`. A snapshot holds `mods/`, `config/`, `resourcepacks/`, `shaderpacks/`, `defaultconfigs/`, `kubejs/`, `scripts/`, the `options*.txt` files and `rml.json`. In an instance made from a modpack it also holds `rml-pack.json` and the other files of the pack, wherever they are. It never holds worlds, logs, screenshots, the game's own downloads or account files: the account directory (`auth_path`), when it lies inside the instance, and `ely-site.json` are left out. Settings such as `jvm_args` are part of `rml.json` and are stored as written.

```rust
use rmlib::extra::instances::Instances;

let instances = Instances::load()?;
let snapshots = instances.snapshots("fun")?;
let saved = snapshots.create(Some("before tinkering"), |_| {})?;
let plan = snapshots.plan_rollback(Some(saved.id))?;
let report = snapshots.rollback(plan.target.id, |event| eprintln!("{event:?}"))?;
```

| `Snapshots` method | Notes |
|---|---|
| `create(message, on_event)` | A manual snapshot |
| `list()` | Oldest first, as `SnapshotInfo`; one whose manifest cannot be read is left out, and no stored file is removed while it is there |
| `plan_rollback(id)` | The `Change`s a rollback would make; `None` picks the newest snapshot |
| `rollback(id, on_event)` | Restores a snapshot; disabled mods (`.disabled`) come back disabled |
| `delete(id, on_event)` | Also frees the files no other snapshot uses |
| `pending()`, `recover(on_event)` | See [Recovery](#recovery) |

The last `KEEP_AUTOMATIC` (10) automatic snapshots are kept; manual ones are never removed automatically.

### Storage

```text
<instance>/.rml/snapshots/
├── <id>.json         one snapshot: paths, SHA-256, sizes, links
├── objects/ab/ab…    file contents, stored once by SHA-256
├── next-id           ids are not reused
├── journal.json      only while a change is in progress
└── lock              one operation at a time
```

The history belongs to the instance: `delete` removes it with the instance, `clone_instance` copies it, and `names` is not affected. It takes disk space in proportion to the distinct files kept. It is not a backup against losing the disk or the instance.

### Recovery

`rollback` first checks every stored file of the target (`SnapshotError::Corrupt` changes nothing), then takes an automatic snapshot, writes the journal and only then changes files. If a step fails, that snapshot is restored (`SnapshotError::RolledBack`). If the process dies, the journal stays: `create`, `delete`, `rollback`, `recover` and `apply_upgrade` restore the snapshot before doing anything else, and `prepare` and `plan_upgrade` return `InstanceError::Interrupted` until then.

### Symbolic links

Links are never followed: a snapshot stores the link, so what it points to is not saved (`SnapshotEvent::LinkNotFollowed`), and nothing is written or removed outside the instance. Manifests naming any other path are refused.

Changing an instance while the game runs is not detected.

A snapshot made by an older version holds fewer directories. Rolling back to it leaves the others as they are. Outside the directories above, a file that the snapshot does not hold is removed only if a later version of the pack brought it and nobody changed it.

## Updating and repairing a modpack

Features `instances` and `modrinth`. `import_mrpack` notes the files of the pack with their hashes in `rml-pack.json`, next to `rml.json`. So does `import_curseforge` for [modpacks of CurseForge](#modpacks-of-curseforge). With this list an instance can be brought to another version of its pack, or get back what it lost. An instance made by an older version has no list: `PackError::NoRecord`.

```rust
use rmlib::extra::instances::{Instances, PackUpdateOptions};

let instances = Instances::load()?;
let plan = instances
    .plan_pack_update("fun", &archive, &PackUpdateOptions::default())
    .await?;
for file in &plan.kept {
    println!("{}: {}", file.path, file.reason.as_str());
}
instances.apply_pack(&plan, |event| eprintln!("{event:?}")).await?;
```

`plan_pack_update` compares the old pack, the new `.mrpack` and the files of the instance. It changes nothing.

`replaced` lists the files of the user that the plan removes or writes over, each with a `ReplacedReason`: `Changed` (the content is not what the pack put there) or `OtherVersion` (a mod of the pack that was installed in another version and is put back).

A pack file behind a symbolic link, such as in a linked `config` or `resourcepacks`, is kept with the reason `Linked` unless it is already as the pack wants it; nothing is written through the link. This holds for a repair too. An update that renames a shader while `config` is linked is still refused when applied, because its settings name the file.

| In the instance | In the new pack | Result |
|---|---|---|
| Not changed | Another version | Replaced |
| Not changed | Gone | Removed |
| Changed setting | The same as before | Left alone, not listed |
| Changed setting | Another version | Kept: `Changed` |
| Changed or damaged mod or pack that is downloaded | Another version | Replaced |
| Changed | Gone | Kept: `Dropped` |
| Deleted | Any other version | Kept: `Deleted` |
| Disabled mod | Another version | Replaced, stays disabled |
| Another file with this name | New | Kept: `Occupied` |
| Another version of the same mod, installed or upgraded by hand | Any version | Replaced: the other mods of the pack are made for that version |
| Its own mod | — | Left alone |

A mod that the pack itself turns on or off follows it, unless the player has switched it. Files get new names with new versions. A renamed file is recognized by the project in its `cdn.modrinth.com` address; without one, the old file is removed and the new one is added, enabled. Mods installed by hand are recognized by their hash, which is looked up on Modrinth only if there are such mods. The names of resource packs and shaders in the game settings follow, as in [an upgrade](#resource-packs-and-shaders), and so does `mods/rml-mods.lock.json`.

| `PackUpdateOptions` field | Meaning |
|---|---|
| `skip` | The optional files to leave out, see [`install_mrpack_without`](modrinth.md#modrinth-modpacks). `None` (default) leaves out those left out before |
| `take` | Paths of `kept` files to take from the pack all the same. A `Dropped` one is not in the pack: `PackError::NoSuchFile` |
| `backup_worlds` | Back up the worlds first, on by default |
| `curseforge`, `downloads` | See [modpacks of CurseForge](#modpacks-of-curseforge) |

`plan_pack_repair` finds missing and changed files of the pack.

| `PackRepairOptions` field | Meaning |
|---|---|
| `archive` | The `.mrpack` of the instance (`PackError::WrongArchive` for another one). Files that were inside it cannot be brought back without it: `NeedsArchive` |
| `files` | The files to bring back, also if they are there but changed. Empty (default) means all that are missing |
| `curseforge`, `downloads` | See [modpacks of CurseForge](#modpacks-of-curseforge) |

A changed mod is listed as `Differs`: it may be damaged or changed on purpose. Changed settings are not listed, and a mod upgraded by hand does not count as missing.

`apply_pack` applies either plan:

1. Downloads and verifies every file into `<instance>/.rml`.
2. For an update, backs up every world that changed since its last [backup](resman-worlds.md), with the reason `Update` (one made at a launch does not count, because the next launches delete it); the two newest of these are kept for each world, until `Worlds::remove_older` deletes them. If that fails, nothing is changed. Without the feature `resman-worlds` an instance with worlds gives `PackError::NoWorldBackup`, unless `backup_worlds` is off. `PackEvent::WorldBackup` tells how far each backup is; dropping the future cancels it.
3. Checks that nothing changed since the plan, takes an automatic snapshot and swaps the files. A failure restores the snapshot.

The Minecraft version and the loader in `rml.json` change only if the pack asks for others; `prepare` installs them. Worlds, logs and account files are never touched, even if the pack has some. A rollback brings back the previous version of the pack, but not the worlds: restore them from the backup. A running game gives `PackError::Running`.

### Modpacks on Modrinth

```rust
use rmlib::extra::instances::{PackUpdateOptions, download_pack_version, find_pack_version};
use rmlib::extra::modrinth::VersionType;

let version = find_pack_version("fabulously-optimized", None, VersionType::Release).await?;
let archive = download_pack_version(&version, temporary_dir).await?;
instances.import_mrpack(&archive, None, |_, _| {}).await?;

let found = instances.pack_update("fun", VersionType::Release).await?;
if let Some(update) = &found.update {
    let archive = download_pack_version(update, temporary_dir).await?;
    let plan = instances.plan_pack_update("fun", &archive, &PackUpdateOptions::default()).await?;
}
```

| Function | Meaning |
|---|---|
| `find_pack_version(project, wanted, channel)` | A version by the slug or id of the pack: `wanted` by its number or id, else the newest one that is at least as stable as `channel`. If a number stands for versions for different loaders or Minecraft versions, the error is `PackError::SeveralVersions` |
| `download_pack_version(version, dir)` | Downloads the `.mrpack` as `dir/pack.mrpack` and checks its SHA-512. Keep it until `apply_pack` is done. A pack for Forge is refused before the download in a build without `forge` |
| `Instances::pack_update(name, channel)` | `PackUpdates` of one instance |
| `Instances::pack_updates(names, channel)` | The same for many with a few requests, as a map by name. Instances without a list of files and packs that Modrinth does not know are left out |
| `Instances::pack_project(name)` | The `Project` of the pack, for its page and icon |

| `PackUpdates` field | Meaning |
|---|---|
| `current` | The version the instance has, found by the SHA-1 of its `.mrpack` |
| `minecraft` | The Minecraft version of the instance |
| `update` | The newest one for this Minecraft version, if it is newer |
| `later_minecraft` | The newest one of all, if it is for a later Minecraft version. Worlds played in it cannot go back |

Versions of the pack for another loader are never offered.

A `.mrpack` that Modrinth does not know gives `PackError::NotOnModrinth`: such an instance is updated with a file.

### Modpacks of CurseForge

Feature `curseforge` too. A modpack of CurseForge is a `.zip` with a `manifest.json`, which names its mods only by numbers. Their files come from the [API](curseforge.md), so each of these functions takes a client with a key.

```rust
use rmlib::extra::curseforge::{CurseForge, ReleaseType, downloads_dir};
use rmlib::extra::instances::{download_curseforge_pack, find_curseforge_pack};

let client = CurseForge::new(&key)?;
let (project, file) =
    find_curseforge_pack(&client, "all-the-mods-10", None, ReleaseType::Release).await?;
let archive =
    download_curseforge_pack(&client, &project, &file, temporary_dir, None).await?;
let made = instances
    .import_curseforge(&client, &archive, None, None, |_, _| {})
    .await?;
for file in &made.blocked {
    println!("{}: {}", file.file_name, file.page);
}
```

| Function | Meaning |
|---|---|
| `is_curseforge_pack(archive)` | Whether the file is one, told by its content |
| `find_curseforge_pack(client, id_or_slug, wanted, channel)` | The project and a file: `wanted` by its number or name, else the newest one that is at least as stable as `channel` |
| `download_curseforge_pack(client, project, file, dir, downloads)` | Downloads it as `dir/pack.zip` and checks its SHA-1. Keep it until `apply_pack` is done |
| `Instances::preview_curseforge(client, archive, downloads)` | `ImportPreview` with the files for a browser in `blocked` |
| `Instances::import_curseforge(client, archive, name, downloads, on_progress)` | Makes the instance: `CurseForgeImport` |
| `Instances::curseforge_update(client, name, channel)`, `curseforge_updates(client, names, channel)` | `CurseForgePackUpdates`, with the fields of `PackUpdates` and the `project`. The version of the instance is found by the fingerprint of its `.zip` |
| `Instances::is_from_curseforge(name)` | Whether the instance is made of such a pack |
| `Instances::awaited_files(name)` | The files of the pack that the instance still waits for |

Files go to `mods`, `resourcepacks`, `shaderpacks` or `datapacks` by the type of their project. Optional files (`"required": false`) are installed disabled: the name ends with `.disabled`. Files that CurseForge does not have any more, that have no SHA-1, or that have no place in an instance, are listed in `left_out`; the rest is installed. A pack for a loader that rmlib cannot install is refused like such a `.mrpack`.

A pack can have [files for a browser](curseforge.md#files-for-a-browser). The instance is made without them and waits for them: `awaited_files` is not empty until they are there. `downloads` is the folder to look for them in, `None` looks nowhere. To finish the instance, repair it:

```rust
use rmlib::extra::instances::PackRepairOptions;

let mut options = PackRepairOptions::default();
options.curseforge = Some(client);
options.downloads = Some(downloads_dir());
let plan = instances.plan_pack_repair("fun", &options).await?;
instances.apply_pack(&plan, |_| {}).await?;
// What is still missing
println!("{}", plan.blocked.len());
```

`plan_pack_update` and `plan_pack_repair` work as for a `.mrpack`, with `curseforge` in their options. An update without it is `PackError::NeedsKey`; a repair then brings back only what was inside the `.zip`. In `PackPlan`, `blocked` lists the files for a browser and `left_out` those that cannot be had. An old version of a mod stays until its replacement is there. If CurseForge does not have an awaited file any more, a repair lists it in `left_out`, and once applied the instance waits for it no longer. `KeptReason` tells why a missing file is not brought back: `BrowserOnly`, `NeedsKey` or `Gone`.

With the feature `resman-mods` mods are also recognized by their ids: a mod of the pack that the player replaced with its version from another site counts as upgraded by hand, not as missing or deleted.

`rml-pack.json` keeps the numbers from the manifest and, for each installed file, its path, size, SHA-1 and the ids of its mods. Titles and addresses are not kept, because the answers of the API may not be stored.

## Upgrading mods

Features `instances`, `modrinth` and `resman-mods`.

```rust
use rmlib::extra::instances::{Instances, UpgradeOptions};

let instances = Instances::load()?;
let plan = instances.plan_upgrade("fun", &UpgradeOptions::default()).await?;
if plan.problems.is_empty() {
    instances.apply_upgrade(&plan, false, |event| eprintln!("{event:?}")).await?;
}
```

`plan_upgrades(&options, concurrency)` checks every instance, at most `concurrency` at once, and returns each name with its plan or its own error.

`plan_upgrade` changes nothing. It identifies the `.jar` and `.jar.disabled` files of `mods` by SHA-1 and asks Modrinth for newer versions for the instance's Minecraft version and loader. `UpgradeOptions::channel` is the least stable release type to take (default `Release`); `files` limits the upgrade to some files; `kind` chooses what to upgrade, see [Resource packs and shaders](#resource-packs-and-shaders).

| `UpgradePlan` field | Meaning |
|---|---|
| `upgrades` | Old and new file and version. A disabled mod stays disabled |
| `added` | Required dependencies that are not installed |
| `unknown` | Jars no asked site knows; left alone |
| `up_to_date`, `skipped` | Kept, the latter with a reason |
| `other_loaders` | Required dependencies left out because they are for other loaders |
| `problems` | `Incompatible`, `MissingDependency`, `DisabledDependency`. `WrongVersion` only comes from `apply_upgrade` |

A version published before the installed one is never chosen. Dependencies are followed for the changed, enabled mods.

A Quilt instance takes the builds for Quilt and for Fabric: the newest release of either, and its Quilt build where it has both. There Quilted Fabric API stands in for Fabric API: a mod that needs Fabric API does not add it beside Quilted Fabric API.

Modrinth does not tell for which loader of a file a dependency is. If a file for several loaders requires a project that has versions only for its other loaders, the project is listed in `other_loaders` and does not block the plan.

A dependency installed from somewhere else than Modrinth is not recognized and shows up in `added`. If [CurseForge is asked](#mods-of-curseforge) too, `apply_upgrade` leaves it out: by then the id in the downloaded file tells that the mod is there.

`apply_upgrade` refuses a plan with problems (`UpgradeError::Blocked`) unless told to ignore them. It downloads and verifies every file into `<instance>/.rml`, checks that the mods accept the versions of each other and that nothing changed since the plan, takes an automatic snapshot and swaps the files. A failure restores the snapshot. An existing `mods/rml-mods.lock.json` is updated for the files it lists and for added mods. A `mods` directory that is a symbolic link is refused.

Which versions a mod accepts is read from its file and compared by the rules of the loader: `depends` and `breaks` of Fabric and Quilt, `dependencies` of NeoForge and Forge. Mods for Forge up to 1.12.2 have nothing that can be compared. Mods that do not fit give `UpgradeError::Blocked` with `Problem::WrongVersion` or `Problem::Incompatible`, before anything is changed. The Minecraft and loader version of the instance count too. Only pairs with a changed mod are reported, and mods that are not found or not readable are left out. Mods inside other files count as present, but what they need themselves is not checked. Neither are the files in which a player overrides dependencies, such as `config/fabric_loader_dependencies.json`: pass `ignore_problems` for these.

`plan_mod_install(name, project_id, channel)` plans a new mod with the required dependencies that are not installed yet, for the same `apply_upgrade`. The requested mod is the first entry of `added` and has an empty `needed_by`; an already installed project gives an empty plan naming the file in `skipped`.

`plan_mod_version_install(name, project_id, version_id)` does the same with a chosen version. If another version of the mod is installed, it is replaced, also by an older one, and is the only entry of `upgrades`. `plan_mods_install(name, project_ids, channel)` adds several projects in one plan; those without a fitting version are listed in `skipped`.

### Mods of CurseForge

With the feature `curseforge`, `UpgradeOptions::curseforge` takes a [client](curseforge.md). Modrinth is asked first, and CurseForge only about the files that Modrinth does not know. Without a client nothing changes.

```rust
let mut options = UpgradeOptions::default();
options.curseforge = Some(client);
let plan = instances.plan_upgrade("fun", &options).await?;
for upgrade in &plan.upgrades {
    println!("{} -> {} ({})", upgrade.file, upgrade.new_file, upgrade.source);
}
```

- `source` of an upgrade or an added mod is `ModSource::Modrinth` or `ModSource::CurseForge`. The dependencies of a mod come from its own site.
- A Quilt instance takes the Quilt build of the newest release here too. The files of a release are recognized by their names without the loader.
- `plan.blocked` lists the new [files for a browser](curseforge.md#files-for-a-browser); the old ones stay. With `UpgradeOptions::downloads` they are taken from that folder.
- If CurseForge fails, the plan is as without it, and `curseforge_error` tells why. `asked_curseforge` tells whether it was asked at all.

`plan_curseforge_install(client, name, &[(project, file)], channel, downloads)` plans adding mods of CurseForge, each by the number of its project and, if one is chosen, of its file. An installed mod is replaced only by a chosen file. Once downloaded, mods are also compared by their ids: one that is there from another site already is not added again as a dependency, and gives `Problem::SameMod` if it was asked for.

### Resource packs and shaders

With `UpgradeOptions::kind` set to `UpgradeKind::ResourcePacks` or `UpgradeKind::Shaders` the same two functions upgrade the `.zip` and `.zip.disabled` files of `resourcepacks` or `shaderpacks`. This needs `modrinth` and any of `resman-mods`, `resman-resourcepacks` and `resman-shaders`; upgrading mods needs `resman-mods` (`UpgradeError::Unsupported` without it).

```rust
use rmlib::extra::instances::{UpgradeKind, UpgradeOptions};

let mut options = UpgradeOptions::default();
options.kind = UpgradeKind::ResourcePacks;
let plan = instances.plan_upgrade("fun", &options).await?;
```

- The instance needs a Minecraft version but no mod loader. Resource packs take versions for `minecraft`, shaders those that share a loader (Iris, OptiFine...) with the installed version.
- Unpacked folders, links and files that are not the main file of their version (another variant of the pack) are listed in `skipped`.
- Dependencies are not followed, since they are mostly mods: `added` and `problems` stay empty.
- When a file gets another name, `apply_upgrade` changes the settings that name it: `resourcePacks` and `incompatibleResourcePacks` in `options.txt`, and `shaderPack` in `optionsshaders.txt`, `config/iris.properties` and `config/oculus.properties`. The options of a shader, `<pack>.zip.txt`, get the new name unless a file of that name exists. All of this is part of the snapshot and is restored on failure.
- A settings file that has to change but is a symbolic link is refused, as its target would not be restored.
- While a game started by rmlib runs in the instance, `apply_upgrade` returns `UpgradeError::Running`: the game would write the old names back.
