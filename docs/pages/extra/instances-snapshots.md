# extra::instances: snapshots and upgrades

## Snapshots

Feature `instances`. A snapshot holds `mods/`, `config/`, `resourcepacks/`, `shaderpacks/`, the `options*.txt` files and `rml.json`. It never holds worlds, logs, screenshots, the game's own downloads or account files: the account directory (`auth_path`), when it lies inside the instance, and `ely-site.json` are left out. Settings such as `jvm_args` are part of `rml.json` and are stored as written.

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
| `list()` | Oldest first, as `SnapshotInfo` |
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

`plan_upgrade` changes nothing. It identifies the `.jar` and `.jar.disabled` files of `mods` by SHA-1 and asks Modrinth for newer versions for the instance's Minecraft version and loader. `UpgradeOptions::channel` is the least stable release type to take (default `Release`); `files` limits the upgrade to some files; `kind` chooses what to upgrade, see [Resource packs and shaders](#resource-packs-and-shaders).

| `UpgradePlan` field | Meaning |
|---|---|
| `upgrades` | Old and new file and version. A disabled mod stays disabled |
| `added` | Required dependencies that are not installed |
| `unknown` | Jars Modrinth does not know; left alone |
| `up_to_date`, `skipped` | Kept, the latter with a reason |
| `other_loaders` | Required dependencies left out because they are for other loaders |
| `problems` | `Incompatible`, `MissingDependency`, `DisabledDependency` |

A version published before the installed one is never chosen. Dependencies are followed for the changed, enabled mods.

A Quilt instance takes the builds for Quilt and for Fabric: the newest release of either, and its Quilt build where it has both. There Quilted Fabric API stands in for Fabric API: a mod that needs Fabric API does not add it beside Quilted Fabric API.

Modrinth does not tell for which loader of a file a dependency is. If a file for several loaders requires a project that has versions only for its other loaders, the project is listed in `other_loaders` and does not block the plan.

A dependency installed from somewhere else than Modrinth is not recognized and shows up in `added`.

`apply_upgrade` refuses a plan with problems (`UpgradeError::Blocked`) unless told to ignore them. It downloads and verifies every file into `<instance>/.rml`, checks that nothing changed since the plan, takes an automatic snapshot and swaps the files. A failure restores the snapshot. An existing `mods/rml-mods.lock.json` is updated for the files it lists and for added mods. A `mods` directory that is a symbolic link is refused.

`plan_mod_install(name, project_id, channel)` plans a new mod with the required dependencies that are not installed yet, for the same `apply_upgrade`. The requested mod is the first entry of `added` and has an empty `needed_by`; an already installed project gives an empty plan naming the file in `skipped`.

`plan_mod_version_install(name, project_id, version_id)` does the same with a chosen version. If another version of the mod is installed, it is replaced, also by an older one, and is the only entry of `upgrades`. `plan_mods_install(name, project_ids, channel)` adds several projects in one plan; those without a fitting version are listed in `skipped`.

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
