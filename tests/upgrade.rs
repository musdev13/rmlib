#![cfg(all(feature = "instances", feature = "modrinth", feature = "resman-mods"))]

#[path = "common/catalog.rs"]
mod catalog;
mod common;

use std::fs;
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use catalog::{Catalog, serve};
use common::{HomeGuard, TempDir, write_file};
use rmlib::extra::instances::{
    InstanceError, Instances, Problem, UpgradeError, UpgradeEvent, UpgradeKind, UpgradeOptions,
    UpgradePlan,
};
use rmlib::extra::modrinth::{VersionType, hash};
use rmlib::extra::profiles::InstanceConfig;
use rmlib::extra::resman::mods::{create_lock, load_lock, save_lock, verify_lock};
use serde_json::{Value, json};

struct Fixture {
    instances: Instances,
    mods: PathBuf,
    catalog: Arc<Mutex<Catalog>>,
    // Holds the environment lock, which also covers the API variable
    _home: HomeGuard,
    tmp: TempDir,
}

/// `a` requires `lib` from its new version on; `b` is disabled.
fn fixture(name: &str) -> Fixture {
    let tmp = TempDir::new(name);
    let home = HomeGuard::new(tmp.path());
    let mut catalog = Catalog::default();
    let needs_lib = json!([{"project_id": "L", "dependency_type": "required"}]);
    catalog.version("a1", "A", 1, "a-1.jar", json!([]));
    catalog.version("a2", "A", 2, "a-2.jar", needs_lib);
    catalog.version("b1", "B", 1, "b-1.jar", json!([]));
    catalog.version("b2", "B", 2, "b-2.jar", json!([]));
    catalog.version("l1", "L", 1, "lib.jar", json!([]));
    catalog.latest.insert("a1".into(), "a2".into());
    catalog.latest.insert("b1".into(), "b2".into());
    let catalog = Arc::new(Mutex::new(catalog));
    // SAFETY: every test holds the environment lock of `HomeGuard`
    unsafe { std::env::set_var("RML_MODRINTH_API", serve(Arc::clone(&catalog))) };

    let instances = Instances::at(tmp.join("instances"));
    let config = InstanceConfig {
        version_id: Some("1.21.1".into()),
        fabric: Some("0.16.0".into()),
        ..Default::default()
    };
    let mods = instances.create("fun", &config).unwrap().dir.join("mods");
    write_file(&mods.join("a-1.jar"), b"a-1.jar");
    write_file(&mods.join("b-1.jar.disabled"), b"b-1.jar");
    write_file(&mods.join("own.jar"), b"own");
    Fixture {
        instances,
        mods,
        catalog,
        _home: home,
        tmp,
    }
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

impl Fixture {
    fn plan_with(&self, options: &UpgradeOptions) -> Result<UpgradePlan, UpgradeError> {
        block_on(self.instances.plan_upgrade("fun", options))
    }

    fn plan(&self) -> UpgradePlan {
        self.plan_with(&UpgradeOptions::default()).unwrap()
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.mods)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn assert_untouched(&self) {
        assert_eq!(self.files(), ["a-1.jar", "b-1.jar.disabled", "own.jar"]);
        assert_eq!(fs::read(self.mods.join("a-1.jar")).unwrap(), b"a-1.jar");
    }

    fn snapshots(&self) -> usize {
        let snapshots = self.instances.snapshots("fun").unwrap();
        assert!(!snapshots.pending());
        snapshots.list().unwrap().len()
    }
}

fn names(plan: &UpgradePlan) -> Vec<(&str, &str)> {
    plan.upgrades
        .iter()
        .map(|u| (u.file.as_str(), u.new_file.as_str()))
        .collect()
}

#[test]
fn upgrades_add_dependencies_and_keep_the_lock() {
    let f = fixture("up_ok");
    let lock_file = f.mods.join("rml-mods.lock.json");
    save_lock(&lock_file, &create_lock(&f.mods).unwrap()).unwrap();

    let plan = f.plan();
    assert_eq!(
        (plan.game_version.as_str(), plan.loader.as_str()),
        ("1.21.1", "fabric")
    );
    assert_eq!(
        names(&plan),
        [
            ("a-1.jar", "a-2.jar"),
            ("b-1.jar.disabled", "b-2.jar.disabled")
        ]
    );
    assert_eq!(plan.added.len(), 1);
    assert_eq!(plan.added[0].needed_by, "a-2.jar");
    assert_eq!(plan.unknown, ["own.jar"]);
    assert!(plan.problems.is_empty());

    fn sendable<T: Send>(future: T) -> T {
        future
    }
    let report = block_on(sendable(f.instances.apply_upgrade(&plan, false, |_| {}))).unwrap();
    assert_eq!((report.upgraded, report.added), (2, 1));
    assert_eq!(
        f.files(),
        [
            "a-2.jar",
            "b-2.jar.disabled",
            "lib.jar",
            "own.jar",
            "rml-mods.lock.json"
        ]
    );
    assert!(
        verify_lock(&f.mods, &load_lock(&lock_file).unwrap())
            .unwrap()
            .is_clean()
    );
    let staging = fs::read_dir(f.mods.parent().unwrap().join(".rml")).unwrap();
    assert_eq!(staging.count(), 1);

    assert!(f.plan().is_empty());
    let snapshots = f.instances.snapshots("fun").unwrap();
    snapshots
        .rollback(report.snapshot.unwrap(), |_| {})
        .unwrap();
    assert_eq!(
        f.files(),
        [
            "a-1.jar",
            "b-1.jar.disabled",
            "own.jar",
            "rml-mods.lock.json"
        ]
    );
    assert!(
        verify_lock(&f.mods, &load_lock(&lock_file).unwrap())
            .unwrap()
            .is_clean()
    );
}

#[test]
fn only_the_chosen_files_are_upgraded() {
    let f = fixture("up_choose");
    let mut options = UpgradeOptions::default();
    options.files = vec!["b-1.jar".into()];
    let plan = f.plan_with(&options).unwrap();
    assert_eq!(names(&plan), [("b-1.jar.disabled", "b-2.jar.disabled")]);
    assert!(plan.added.is_empty());
    options.files = vec!["nope.jar".into()];
    assert!(matches!(
        f.plan_with(&options),
        Err(UpgradeError::NoSuchMod(_))
    ));
}

#[test]
fn channels_and_no_downgrades() {
    let f = fixture("up_channel");
    f.catalog
        .lock()
        .unwrap()
        .set("a2", "version_type", json!("beta"));
    f.catalog
        .lock()
        .unwrap()
        .set("b2", "date_published", json!("2023-01-01T00:00:00Z"));
    let plan = f.plan();
    assert!(plan.is_empty(), "{plan:?}");
    assert_eq!(plan.up_to_date, ["a-1.jar", "b-1.jar.disabled"]);

    let mut options = UpgradeOptions::default();
    options.channel = VersionType::Beta;
    let plan = f.plan_with(&options).unwrap();
    assert_eq!(names(&plan), [("a-1.jar", "a-2.jar")]);
}

#[test]
fn incompatibilities_block_unless_ignored() {
    let f = fixture("up_conflict");
    f.catalog.lock().unwrap().set(
        "a2",
        "dependencies",
        json!([
            {"project_id": "B", "dependency_type": "incompatible"},
            {"project_id": "gone", "dependency_type": "required"},
        ]),
    );
    // A disabled mod conflicts with nothing
    let plan = f.plan();
    assert_eq!(plan.problems.len(), 1, "{:?}", plan.problems);
    assert!(matches!(
        &plan.problems[0],
        Problem::MissingDependency { .. }
    ));

    fs::rename(f.mods.join("b-1.jar.disabled"), f.mods.join("b-1.jar")).unwrap();
    let plan = f.plan();
    assert!(plan.problems.contains(&Problem::Incompatible {
        file: "a-2.jar".into(),
        other: "b-2.jar".into()
    }));
    let error = block_on(f.instances.apply_upgrade(&plan, false, |_| {})).unwrap_err();
    assert!(matches!(error, UpgradeError::Blocked(_)), "{error}");
    assert_eq!(f.files(), ["a-1.jar", "b-1.jar", "own.jar"]);
    assert_eq!(f.snapshots(), 0);
    block_on(f.instances.apply_upgrade(&plan, true, |_| {})).unwrap();
    assert_eq!(f.files(), ["a-2.jar", "b-2.jar", "own.jar"]);
}

#[test]
fn a_mod_is_installed_before_the_first_launch() {
    let f = fixture("up_first");
    fs::remove_dir_all(&f.mods).unwrap();
    let plan = block_on(
        f.instances
            .plan_mod_install("fun", "B", VersionType::Release),
    );
    block_on(f.instances.apply_upgrade(&plan.unwrap(), false, |_| {})).unwrap();
    assert_eq!(f.files(), ["b-2.jar"]);
}

#[test]
fn mods_that_do_not_accept_each_other_block_unless_ignored() {
    let f = fixture("up_versions");
    let mod_jar = |metadata: Value| {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(metadata.to_string().as_bytes()).unwrap();
        zip.finish().unwrap().into_inner()
    };
    let new = mod_jar(json!({"id": "a", "version": "2.0+mc1.21"}));
    let hashes = json!({"sha1": hash::sha1_bytes(&new), "sha512": hash::sha512_bytes(&new)});
    {
        let mut catalog = f.catalog.lock().unwrap();
        catalog.files.insert("/files/a-2.jar".into(), new);
        let version = catalog.versions.iter_mut().find(|v| v["id"] == "a2");
        version.unwrap()["files"][0]["hashes"] = hashes;
    }
    let own = json!({"id": "own", "version": "1", "depends": {"a": "1.x"}});
    fs::write(f.mods.join("own.jar"), mod_jar(own)).unwrap();

    let plan = f.plan();
    assert!(plan.problems.is_empty());
    let error = block_on(f.instances.apply_upgrade(&plan, false, |_| {})).unwrap_err();
    let UpgradeError::Blocked(problems) = &error else {
        panic!("{error}")
    };
    let lines: Vec<String> = problems.iter().map(|p| p.to_string()).collect();
    assert_eq!(lines, ["own.jar requires a 1.x, not 2.0+mc1.21"]);
    f.assert_untouched();
    assert_eq!(f.snapshots(), 0);

    block_on(f.instances.apply_upgrade(&plan, true, |_| {})).unwrap();
    assert!(f.files().contains(&"a-2.jar".to_string()));
}

/// One file for several loaders requires what each of them needs.
#[test]
fn dependencies_for_other_loaders_do_not_block() {
    let f = fixture("up_other_loader");
    {
        let mut catalog = f.catalog.lock().unwrap();
        let needs = json!([
            {"project_id": "kotlin", "dependency_type": "required"},
            {"project_id": "kotlin-forge", "dependency_type": "required"},
        ]);
        catalog.version("z1", "Z", 1, "z.jar", needs);
        catalog.set("z1", "loaders", json!(["fabric", "neoforge"]));
        catalog.version("k1", "kotlin", 1, "kotlin.jar", json!([]));
        catalog.version("kf1", "kotlin-forge", 1, "kotlin-forge.jar", json!([]));
        catalog.set("kf1", "loaders", json!(["forge", "neoforge"]));
    }
    let plan = || {
        let install = f
            .instances
            .plan_mod_install("fun", "Z", VersionType::Release);
        block_on(install).unwrap()
    };
    let found = plan();
    assert!(found.problems.is_empty(), "{:?}", found.problems);
    let added: Vec<&str> = found.added.iter().map(|m| m.file.as_str()).collect();
    assert_eq!(added, ["z.jar", "kotlin.jar"]);
    assert_eq!(found.other_loaders.len(), 1);
    assert_eq!(
        found.other_loaders[0].to_string(),
        "Mod kotlin-forge: z.jar needs it only on forge, neoforge"
    );

    // For this loader, but not for this Minecraft
    let set = |id: &str, key: &str, value| f.catalog.lock().unwrap().set(id, key, value);
    set("k1", "game_versions", json!(["1.20"]));
    let problems = plan().problems;
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(
        problems[0].to_string(),
        "z.jar requires Mod kotlin (kotlin), which cannot be installed"
    );
    set("k1", "game_versions", json!(["1.21.1"]));

    // A file for this loader alone needs all that it names
    set("z1", "loaders", json!(["fabric"]));
    let found = plan();
    assert!(found.other_loaders.is_empty());
    assert_eq!(found.problems.len(), 1, "{:?}", found.problems);
}

#[test]
fn a_bad_download_changes_nothing() {
    let f = fixture("up_download");
    let plan = f.plan();
    f.catalog
        .lock()
        .unwrap()
        .files
        .insert("/files/lib.jar".into(), b"tampered".to_vec());
    let error = block_on(f.instances.apply_upgrade(&plan, false, |_| {})).unwrap_err();
    assert!(matches!(error, UpgradeError::Modrinth(_)), "{error}");
    f.assert_untouched();
    assert_eq!(f.snapshots(), 0);
}

#[test]
fn a_stale_plan_changes_nothing() {
    let f = fixture("up_stale");
    let plan = f.plan();
    write_file(&f.mods.join("a-1.jar"), b"replaced by the user");
    let error = block_on(f.instances.apply_upgrade(&plan, false, |_| {})).unwrap_err();
    assert!(matches!(error, UpgradeError::Changed(_)), "{error}");
    assert_eq!(f.files(), ["a-1.jar", "b-1.jar.disabled", "own.jar"]);
    assert_eq!(f.snapshots(), 0);
}

#[test]
fn a_failed_swap_restores_the_previous_state() {
    let f = fixture("up_fail");
    let plan = f.plan();
    let blocker: &Path = &f.mods.join("lib.jar");
    let error = block_on(f.instances.apply_upgrade(&plan, false, |event| {
        // The last file cannot be moved in: something is in its place
        if matches!(&event, UpgradeEvent::Installing(name) if name == "lib.jar") {
            fs::create_dir_all(blocker.join("full")).unwrap();
        }
    }))
    .unwrap_err();
    assert!(matches!(error, UpgradeError::RolledBack(_)), "{error}");
    fs::remove_dir_all(blocker).unwrap();
    f.assert_untouched();
    assert_eq!(
        fs::read(f.mods.join("b-1.jar.disabled")).unwrap(),
        b"b-1.jar"
    );
    assert_eq!(f.snapshots(), 1);
}

#[test]
fn a_killed_upgrade_is_recovered() {
    let f = fixture("up_crash");
    let plan = f.plan();
    let crash = catch_unwind(AssertUnwindSafe(|| {
        block_on(f.instances.apply_upgrade(&plan, false, |event| {
            let second = matches!(&event, UpgradeEvent::Installing(name) if name != "a-2.jar");
            assert!(!second, "crash");
        }))
    }));
    assert!(crash.is_err());
    assert_eq!(f.files(), ["a-2.jar", "own.jar"]);
    assert!(matches!(
        f.plan_with(&UpgradeOptions::default()),
        Err(UpgradeError::Instance(InstanceError::Interrupted(_)))
    ));
    let snapshots = f.instances.snapshots("fun").unwrap();
    assert!(snapshots.recover(|_| {}).unwrap().is_some());
    f.assert_untouched();
}

#[test]
fn instances_it_cannot_upgrade_are_refused() {
    let f = fixture("up_refused");
    let mut instance = f.instances.get("fun").unwrap();
    instance.config.fabric = None;
    f.instances.save(&instance).unwrap();
    assert!(matches!(
        f.plan_with(&UpgradeOptions::default()),
        Err(UpgradeError::NoLoader(_))
    ));

    #[cfg(unix)]
    {
        instance.config.fabric = Some("0.16.0".into());
        f.instances.save(&instance).unwrap();
        let outside = f.tmp.join("outside");
        fs::rename(&f.mods, &outside).unwrap();
        std::os::unix::fs::symlink(&outside, &f.mods).unwrap();
        assert!(matches!(
            f.plan_with(&UpgradeOptions::default()),
            Err(UpgradeError::LinkedModsDir(_))
        ));
    }
    let _ = &f.tmp;
}

#[test]
fn a_new_mod_comes_with_its_missing_dependencies() {
    let f = fixture("up_install");
    f.catalog.lock().unwrap().version(
        "c1",
        "C",
        1,
        "c.jar",
        json!([{"project_id": "L", "dependency_type": "required"}]),
    );
    let install = |project: &str| {
        block_on(
            f.instances
                .plan_mod_install("fun", project, VersionType::Release),
        )
    };

    let plan = install("C").unwrap();
    assert!(plan.upgrades.is_empty());
    assert_eq!(
        plan.added
            .iter()
            .map(|m| (m.file.as_str(), m.needed_by.as_str()))
            .collect::<Vec<_>>(),
        [("c.jar", ""), ("lib.jar", "c.jar")]
    );
    f.assert_untouched();
    block_on(f.instances.apply_upgrade(&plan, false, |_| {})).unwrap();
    assert_eq!(
        f.files(),
        ["a-1.jar", "b-1.jar.disabled", "c.jar", "lib.jar", "own.jar"]
    );
    let snapshots = f.instances.snapshots("fun").unwrap().list().unwrap();
    assert_eq!(snapshots[0].message.as_deref(), Some("before mod install"));

    let again = install("C").unwrap();
    assert!(again.is_empty());
    assert_eq!(again.skipped[0].file, "c.jar");
    // Installed but disabled still counts
    assert!(install("B").unwrap().is_empty());
    assert!(matches!(install("nothing"), Err(UpgradeError::Modrinth(_))));
}

#[test]
fn a_chosen_version_is_added_or_replaces_the_installed_one() {
    let f = fixture("up_chosen");
    {
        let mut catalog = f.catalog.lock().unwrap();
        catalog.version("c1", "C", 1, "c-1.jar", json!([]));
        catalog.version("c2", "C", 2, "c-2.jar", json!([]));
        catalog.version("old", "C", 3, "c-old.jar", json!([]));
        catalog.set("old", "game_versions", json!(["1.20"]));
        catalog.set("c1", "version_type", json!("beta"));
    }
    let plan = |project: &str, version: &str| {
        block_on(
            f.instances
                .plan_mod_version_install("fun", project, version),
        )
    };
    let apply = |plan: &UpgradePlan| {
        block_on(f.instances.apply_upgrade(plan, false, |_| {})).unwrap();
    };
    // Not the newest, and not a release
    let added = plan("C", "c1").unwrap();
    assert_eq!(added.added[0].file, "c-1.jar");
    apply(&added);
    assert!(plan("C", "c1").unwrap().is_empty());

    apply(&plan("C", "c2").unwrap());
    let back = plan("C", "c1").unwrap();
    assert!(back.added.is_empty());
    assert_eq!(back.upgrades[0].to_version, "c1");
    apply(&back);
    assert!(f.files().contains(&"c-1.jar".to_string()));
    assert!(!f.files().contains(&"c-2.jar".to_string()));

    // It stays disabled, and what the new version needs is added
    apply(&plan("B", "b2").unwrap());
    assert!(f.files().contains(&"b-2.jar.disabled".to_string()));
    let with_lib = plan("A", "a2").unwrap();
    assert_eq!(with_lib.added[0].file, "lib.jar");

    for (project, version) in [("C", "old"), ("C", "a2"), ("C", "nothing")] {
        assert!(plan(project, version).is_err(), "{version}");
    }
}

#[test]
fn several_mods_are_added_in_one_plan() {
    let f = fixture("up_several");
    {
        let mut catalog = f.catalog.lock().unwrap();
        let needs_lib = json!([{"project_id": "L", "dependency_type": "required"}]);
        catalog.version("c1", "C", 1, "c.jar", needs_lib);
        catalog.version("d1", "D", 1, "d.jar", json!([]));
        catalog.version("e1", "E", 1, "e.jar", json!([]));
        catalog.set("e1", "game_versions", json!(["1.20"]));
    }
    // One asked for that another needs is added once
    let ids = ["C", "D", "E", "A", "L"].map(String::from);
    let release = VersionType::Release;
    let plan = block_on(f.instances.plan_mods_install("fun", &ids, release)).unwrap();
    let added: Vec<&str> = plan.added.iter().map(|m| m.file.as_str()).collect();
    assert_eq!(added, ["c.jar", "d.jar", "lib.jar"]);
    let skipped: Vec<&str> = plan.skipped.iter().map(|m| m.file.as_str()).collect();
    assert_eq!(skipped, ["E", "a-1.jar"]);
    block_on(f.instances.apply_upgrade(&plan, false, |_| {})).unwrap();
    assert!(f.files().contains(&"d.jar".to_string()));
}

const OPTIONS: &str =
    "fov:0.5\r\nresourcePacks:[\"vanilla\",\"file/p-1.zip\",\"file/own.zip\"]\r\nlang:en_us\r\n";
const IRIS: &str = "#comment\nenableShaders=true\nshaderPack=s-1.zip\n";

/// An instance without a loader, with a resource pack and a shader to upgrade.
fn packs(name: &str) -> Fixture {
    let f = fixture(name);
    let mut instance = f.instances.get("fun").unwrap();
    instance.config.fabric = None;
    f.instances.save(&instance).unwrap();
    {
        let mut catalog = f.catalog.lock().unwrap();
        let needs_mod = json!([{"project_id": "A", "dependency_type": "required"}]);
        for (id, project, date, loaders) in [
            ("p-1", "P", 1, json!(["minecraft"])),
            ("p-2", "P", 2, json!(["minecraft"])),
            ("q-1", "Q", 1, json!(["minecraft"])),
            ("q-2", "Q", 2, json!(["minecraft"])),
            ("s-1", "S", 1, json!(["iris", "optifine"])),
            ("s-2", "S", 2, json!(["iris"])),
            ("s-3", "S", 3, json!(["canvas"])),
            ("t-1", "T", 1, json!(["canvas"])),
        ] {
            catalog.version(id, project, date, &format!("{id}.zip"), needs_mod.clone());
            catalog.set(id, "loaders", loaders);
        }
        for (old, new) in [("p-1", "p-2"), ("q-1", "q-2"), ("s-1", "s-3")] {
            catalog.latest.insert(old.into(), new.into());
        }
    }
    let dir = f.dir();
    for name in ["p-1.zip", "q-1.zip.disabled", "own.zip"] {
        let content = name.trim_end_matches(".disabled");
        write_file(&dir.join("resourcepacks").join(name), content.as_bytes());
    }
    for name in ["s-1.zip", "t-1.zip"] {
        write_file(&dir.join("shaderpacks").join(name), name.as_bytes());
    }
    write_file(&dir.join("resourcepacks/folder/pack.mcmeta"), b"{}");
    write_file(&dir.join("shaderpacks/s-1.zip.txt"), b"SHADOWS=off");
    write_file(&dir.join("options.txt"), OPTIONS.as_bytes());
    write_file(&dir.join("optionsshaders.txt"), b"shaderPack=s-1.zip\n");
    write_file(&dir.join("config/iris.properties"), IRIS.as_bytes());
    f
}

/// Every file with its content, without what rml keeps for itself.
fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.ends_with(".rml") || path.ends_with("rml-playtime") {
            continue;
        }
        if path.is_dir() {
            found.extend(tree(&path));
        } else {
            let content = fs::read(&path).unwrap();
            found.push((path, content));
        }
    }
    found.sort();
    found
}

impl Fixture {
    fn dir(&self) -> &Path {
        self.mods.parent().unwrap()
    }

    fn plan_kind(&self, kind: UpgradeKind) -> UpgradePlan {
        let mut options = UpgradeOptions::default();
        options.kind = kind;
        self.plan_with(&options).unwrap()
    }

    fn apply(&self, plan: &UpgradePlan) -> Result<u64, UpgradeError> {
        block_on(self.instances.apply_upgrade(plan, false, |_| {})).map(|r| r.snapshot.unwrap())
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.dir().join(file)).unwrap()
    }
}

#[test]
fn resource_packs_are_upgraded_and_stay_chosen() {
    let f = packs("up_packs");
    let before = tree(f.dir());
    let plan = f.plan_kind(UpgradeKind::ResourcePacks);
    assert_eq!(plan.target(), "Minecraft 1.21.1, minecraft");
    assert_eq!(
        names(&plan),
        [
            ("p-1.zip", "p-2.zip"),
            ("q-1.zip.disabled", "q-2.zip.disabled")
        ]
    );
    // What a pack needs is a mod
    assert!(plan.added.is_empty() && plan.problems.is_empty());
    assert_eq!(plan.unknown, ["own.zip"]);
    assert_eq!(plan.skipped[0].file, "folder");

    let snapshot = f.apply(&plan).unwrap();
    assert_eq!(f.read("resourcepacks/p-2.zip"), "p-2.zip");
    assert_eq!(f.read("resourcepacks/q-2.zip.disabled"), "q-2.zip");
    assert!(!f.dir().join("resourcepacks/p-1.zip").exists());
    assert_eq!(f.read("options.txt"), OPTIONS.replace("p-1", "p-2"));
    let snapshots = f.instances.snapshots("fun").unwrap();
    assert_eq!(
        snapshots.list().unwrap()[0].message.as_deref(),
        Some("before resource packs upgrade")
    );
    snapshots.rollback(snapshot, |_| {}).unwrap();
    assert_eq!(tree(f.dir()), before);

    let mut options = UpgradeOptions::default();
    options.kind = UpgradeKind::ResourcePacks;
    options.files = vec!["folder".into()];
    assert!(matches!(
        f.plan_with(&options),
        Err(UpgradeError::NoSuchPack(_))
    ));
}

#[test]
fn shaders_keep_their_loader_choice_and_options() {
    let f = packs("up_shaders");
    // The newest is for another loader, so the one before it is taken
    let plan = f.plan_kind(UpgradeKind::Shaders);
    assert_eq!(plan.loader, "canvas, iris, optifine");
    assert_eq!(names(&plan), [("s-1.zip", "s-2.zip")]);
    assert_eq!(plan.up_to_date, ["t-1.zip"]);
    f.apply(&plan).unwrap();
    assert_eq!(f.read("shaderpacks/s-2.zip"), "s-2.zip");
    assert_eq!(f.read("shaderpacks/s-2.zip.txt"), "SHADOWS=off");
    assert!(!f.dir().join("shaderpacks/s-1.zip.txt").exists());
    assert_eq!(f.read("optionsshaders.txt"), "shaderPack=s-2.zip\n");
    assert_eq!(f.read("config/iris.properties"), IRIS.replace("s-1", "s-2"));
}

#[test]
fn existing_shader_options_are_not_overwritten() {
    let f = packs("up_shader_options");
    write_file(&f.dir().join("shaderpacks/s-2.zip.txt"), b"SHADOWS=on");
    f.apply(&f.plan_kind(UpgradeKind::Shaders)).unwrap();
    assert_eq!(f.read("shaderpacks/s-1.zip.txt"), "SHADOWS=off");
    assert_eq!(f.read("shaderpacks/s-2.zip.txt"), "SHADOWS=on");
}

#[test]
fn a_failed_pack_upgrade_restores_the_choice_too() {
    for (kind, new) in [
        (UpgradeKind::ResourcePacks, "resourcepacks/q-2.zip.disabled"),
        (UpgradeKind::Shaders, "shaderpacks/s-2.zip"),
    ] {
        let f = packs("up_packs_fail");
        let before = tree(f.dir());
        let plan = f.plan_kind(kind);
        let blocker = f.dir().join(new);
        let error = block_on(f.instances.apply_upgrade(&plan, false, |event| {
            if matches!(&event, UpgradeEvent::Installing(name) if new.ends_with(name.as_str())) {
                // The settings were changed by now
                assert_ne!(tree(f.dir()), before);
                fs::create_dir_all(blocker.join("full")).unwrap();
            }
        }))
        .unwrap_err();
        assert!(matches!(error, UpgradeError::RolledBack(_)), "{error}");
        fs::remove_dir_all(&blocker).unwrap();
        assert_eq!(tree(f.dir()), before);
    }
}

#[test]
fn another_variant_of_a_pack_is_left_alone() {
    let f = packs("up_variant");
    let mut files = f.catalog.lock().unwrap().by_id("p-1").unwrap()["files"].clone();
    files[0]["primary"] = json!(false);
    let mut main = files[0].clone();
    main["primary"] = json!(true);
    main["hashes"]["sha1"] = json!(hash::sha1_bytes(b"main"));
    files.as_array_mut().unwrap().push(main);
    f.catalog.lock().unwrap().set("p-1", "files", files);
    let plan = f.plan_kind(UpgradeKind::ResourcePacks);
    assert_eq!(names(&plan), [("q-1.zip.disabled", "q-2.zip.disabled")]);
    assert!(plan.skipped.iter().any(|s| s.file == "p-1.zip"));
}

#[test]
fn packs_are_not_upgraded_while_the_game_runs() {
    let f = packs("up_running");
    let plan = f.plan_kind(UpgradeKind::ResourcePacks);
    let session = f.dir().join("rml-playtime/sessions/1.lock");
    write_file(&session, b"");
    let lock = fs::File::options().write(true).open(&session).unwrap();
    lock.lock().unwrap();
    let error = f.apply(&plan).unwrap_err();
    assert!(matches!(error, UpgradeError::Running(_)), "{error}");
    assert_eq!(f.snapshots(), 0);
    drop(lock);
    f.apply(&plan).unwrap();
}

#[cfg(unix)]
#[test]
fn settings_outside_the_instance_are_not_changed() {
    let f = packs("up_linked_options");
    let plan = f.plan_kind(UpgradeKind::ResourcePacks);
    let shared = f.tmp.join("options.txt");
    let options = f.dir().join("options.txt");
    fs::rename(&options, &shared).unwrap();
    std::os::unix::fs::symlink(&shared, &options).unwrap();
    let error = f.apply(&plan).unwrap_err();
    assert!(matches!(error, UpgradeError::LinkedModsDir(_)), "{error}");
    assert_eq!(fs::read_to_string(&shared).unwrap(), OPTIONS);
    assert!(f.dir().join("resourcepacks/p-1.zip").is_file());
}

#[cfg(feature = "quilt")]
const FABRIC_API: &str = "P7dR8mSH";
#[cfg(feature = "quilt")]
const QUILTED_FABRIC_API: &str = "qvIfYCYJ";

/// The fixture as a Quilt instance, with `c` that needs Fabric API.
#[cfg(feature = "quilt")]
fn quilt(name: &str) -> Fixture {
    let f = fixture(name);
    let mut instance = f.instances.get("fun").unwrap();
    instance.config.fabric = None;
    instance.config.quilt = Some("0.29.2".into());
    f.instances.save(&instance).unwrap();
    let mut catalog = f.catalog.lock().unwrap();
    catalog.version("fa1", FABRIC_API, 1, "fabric-api.jar", json!([]));
    catalog.version("q1", QUILTED_FABRIC_API, 1, "qfapi.jar", json!([]));
    catalog.set("q1", "loaders", json!(["quilt"]));
    let needs = |project: &str| json!([{"project_id": project, "dependency_type": "required"}]);
    catalog.version("c1", "C", 1, "c.jar", needs(FABRIC_API));
    catalog.version("d1", "D", 1, "d.jar", needs(QUILTED_FABRIC_API));
    drop(catalog);
    f
}

#[cfg(feature = "quilt")]
#[test]
fn quilt_takes_fabric_mods_and_prefers_its_own_builds() {
    let f = quilt("up_quilt");
    {
        let mut catalog = f.catalog.lock().unwrap();
        // The newest release of `a` has a build for each loader, that of `b` only one
        catalog.set("a2", "version_number", json!("2.0+fabric"));
        catalog.version("a2q", "A", 2, "a-2-quilt.jar", json!([]));
        catalog.set("a2q", "loaders", json!(["quilt"]));
        catalog.set("a2q", "version_number", json!("2.0+quilt"));
        catalog.latest.insert("a1@quilt".into(), "a2q".into());
        catalog.version("b0q", "B", 1, "b-0-quilt.jar", json!([]));
        catalog.set("b0q", "loaders", json!(["quilt"]));
        catalog.latest.insert("b1@quilt".into(), "b0q".into());
    }
    let plan = f.plan();
    assert_eq!(plan.loader, "quilt, fabric");
    assert_eq!(
        names(&plan),
        [
            ("a-1.jar", "a-2-quilt.jar"),
            ("b-1.jar.disabled", "b-2.jar.disabled")
        ]
    );
    // The same through the list of versions
    fs::remove_file(f.mods.join("a-1.jar")).unwrap();
    let install = f
        .instances
        .plan_mod_install("fun", "A", VersionType::Release);
    assert_eq!(block_on(install).unwrap().added[0].file, "a-2-quilt.jar");
}

#[cfg(feature = "quilt")]
#[test]
fn quilt_never_gets_both_fabric_apis() {
    let f = quilt("up_qfapi");
    let install = |projects: &[&str]| {
        let projects: Vec<String> = projects.iter().map(|p| p.to_string()).collect();
        let plan = f
            .instances
            .plan_mods_install("fun", &projects, VersionType::Release);
        let plan = block_on(plan).unwrap();
        let added: Vec<String> = plan.added.iter().map(|m| m.file.clone()).collect();
        (added, plan)
    };
    // Without the one of Quilt, that of Fabric is what the mod asks for
    assert_eq!(install(&["C"]).0, ["c.jar", "fabric-api.jar"]);
    // The dependency that brings the one of Quilt may come later
    let (added, plan) = install(&["C", "D"]);
    assert_eq!(added, ["c.jar", "d.jar", "qfapi.jar"]);
    assert!(plan.problems.is_empty(), "{:?}", plan.problems);

    write_file(&f.mods.join("qfapi.jar"), b"qfapi.jar");
    assert_eq!(install(&["C"]).0, ["c.jar"]);
    let (added, plan) = install(&[FABRIC_API]);
    assert!(added.is_empty());
    assert_eq!(plan.skipped[0].file, "qfapi.jar");

    // The other way round it is a conflict to solve by hand
    fs::remove_file(f.mods.join("qfapi.jar")).unwrap();
    write_file(&f.mods.join("fabric-api.jar"), b"fabric-api.jar");
    let (_, plan) = install(&["D"]);
    assert!(
        matches!(&plan.problems[..], [Problem::Incompatible { file, other }]
            if file == "qfapi.jar" && other == "fabric-api.jar"),
        "{:?}",
        plan.problems
    );
}

#[test]
fn a_fabric_instance_is_not_offered_quilt_builds() {
    let f = fixture("up_not_quilt");
    f.catalog
        .lock()
        .unwrap()
        .set("a2", "loaders", json!(["quilt"]));
    assert!(!names(&f.plan()).iter().any(|(old, _)| *old == "a-1.jar"));
}

#[cfg(feature = "quilt")]
#[test]
fn installing_for_quilt_falls_back_to_fabric() {
    use rmlib::extra::modrinth::dto::InstallParams;
    use rmlib::extra::modrinth::{fallback_loaders, install::install_project};

    let f = quilt("up_quilt_cli");
    let game = f.tmp.join("game");
    let install = |project: &str, fallback: bool| {
        let params = InstallParams {
            game_path: Some(game.clone()),
            minecraft_version: Some("1.21.1".into()),
            loader: Some("quilt".into()),
            fallback_loaders: fallback_loaders("quilt")
                .iter()
                .filter(|_| fallback)
                .map(|l| l.to_string())
                .collect(),
            install_required_dependencies: true,
            ..Default::default()
        };
        block_on(install_project(project, &params)).map(|done| {
            let files = done.installed.into_iter().map(|file| file.filename);
            files.collect::<Vec<_>>()
        })
    };
    assert!(install("C", false).is_err());
    assert_eq!(install("C", true).unwrap(), ["c.jar", "fabric-api.jar"]);
    fs::remove_dir_all(&game).unwrap();
    assert_eq!(install("D", true).unwrap(), ["d.jar", "qfapi.jar"]);
    assert_eq!(install("C", true).unwrap(), ["c.jar"]);
}

#[test]
fn installing_into_a_folder_takes_all_that_is_needed() {
    use rmlib::extra::modrinth::dto::InstallParams;
    use rmlib::extra::modrinth::install::{
        install_from_hash, install_known, install_project, install_version,
    };
    use rmlib::extra::modrinth::project::get_project;
    use rmlib::extra::modrinth::version::get_version;

    let f = fixture("up_folder");
    {
        let mut catalog = f.catalog.lock().unwrap();
        let needs = json!([
            {"project_id": "R", "dependency_type": "required"},
            {"version_id": "l1", "dependency_type": "required"},
            {"version_id": "gone", "dependency_type": "required"},
        ]);
        catalog.version("e1", "E", 1, "e.jar", needs);
        catalog.version("r1", "R", 1, "r.zip", json!([]));
        catalog.set("r1", "loaders", json!(["minecraft"]));
        catalog.types.insert("R".into(), "resourcepack".into());
    }
    let game = f.tmp.join("game");
    let params = InstallParams {
        game_path: Some(game.clone()),
        minecraft_version: Some("1.21.1".into()),
        loader: Some("fabric".into()),
        install_required_dependencies: true,
        ..Default::default()
    };
    let sha1 = hash::sha1_bytes(b"e.jar");
    for way in 0..4 {
        let done = match way {
            0 => block_on(install_project("E", &params)),
            1 => block_on(install_version("e1", &params)),
            2 => {
                let project = block_on(get_project("E")).unwrap();
                let version = block_on(get_version("e1")).unwrap();
                block_on(install_known(&project, &version, &params))
            }
            _ => block_on(install_from_hash(&sha1, &params)),
        }
        .unwrap();
        let files: Vec<_> = done.installed.iter().map(|file| &file.filename).collect();
        assert_eq!(files, ["e.jar", "r.zip", "lib.jar"]);
        let skipped: Vec<_> = done.skipped.iter().map(|s| &s.project_id).collect();
        assert_eq!(skipped, ["gone"]);
        assert!(game.join("resourcepacks/r.zip").is_file());
        fs::remove_dir_all(&game).unwrap();
    }
    let pack = block_on(install_project("R", &params)).unwrap();
    assert_eq!(pack.installed[0].filename, "r.zip");
    let shader = |loader: &str, wanted: &str| {
        let mut catalog = f.catalog.lock().unwrap();
        catalog.types.insert("R".into(), "shader".into());
        catalog.set("r1", "loaders", json!([loader]));
        drop(catalog);
        let mut params = params.clone();
        params.loader = Some(wanted.into());
        block_on(install_project("R", &params)).is_ok()
    };
    assert!(shader("iris", "fabric") && shader("iris", "iris"));
    assert!(!shader("iris", "optifine"));
    let error = block_on(install_project("typo", &params)).unwrap_err();
    assert_eq!(error.to_string(), "not found: project/typo");
}

#[test]
fn a_mod_is_installed_with_all_that_it_needs_or_not() {
    use rmlib::extra::modrinth::dto::InstallParams;
    use rmlib::extra::modrinth::install::install_project;

    let f = fixture("up_whole");
    {
        let mut catalog = f.catalog.lock().unwrap();
        let needs = json!([
            {"project_id": "L", "version_id": "l2", "dependency_type": "required"},
            {"project_id": "B", "dependency_type": "required"},
        ]);
        catalog.version("e1", "E", 1, "e.jar", needs);
        catalog.version("l2", "L", 2, "lib-2.jar", json!([]));
        catalog.files.remove("/files/b-1.jar");
    }
    let game = f.tmp.join("game");
    let params = InstallParams {
        game_path: Some(game.clone()),
        minecraft_version: Some("1.21.1".into()),
        loader: Some("fabric".into()),
        install_required_dependencies: true,
        ..Default::default()
    };
    let install = || {
        block_on(install_project("E", &params)).map(|done| {
            let files = done.installed.into_iter().map(|file| file.filename);
            files.collect::<Vec<_>>()
        })
    };
    let error = install().unwrap_err().to_string();
    assert!(error.contains("b-1.jar"), "{error}");
    assert_eq!(fs::read_dir(game.join("mods")).unwrap().count(), 0);

    let file = ("/files/b-1.jar".to_string(), b"b-1.jar".to_vec());
    f.catalog.lock().unwrap().files.extend([file]);
    for part in ["/projects", "/project/B/version"] {
        f.catalog.lock().unwrap().down = Some(part);
        assert!(install().is_err(), "{part}");
        assert_eq!(fs::read_dir(game.join("mods")).unwrap().count(), 0);
    }
    f.catalog.lock().unwrap().down = None;
    f.catalog.lock().unwrap().asked.clear();
    // Not the version that it names: another mod may need the newest one
    assert_eq!(install().unwrap(), ["e.jar", "lib.jar", "b-1.jar"]);
    let asked = &f.catalog.lock().unwrap().asked;
    let of_projects = asked.iter().filter(|path| path.starts_with("/projects"));
    assert_eq!(of_projects.count(), 1, "{asked:?}");
}

#[test]
fn dependencies_are_asked_about_together() {
    let f = fixture("up_together");
    let mut catalog = f.catalog.lock().unwrap();
    let needs = json!([
        {"project_id": "G", "dependency_type": "required"},
        {"project_id": "H", "dependency_type": "required"},
        {"project_id": "I", "version_id": "i1", "dependency_type": "required"},
        {"version_id": "k1", "dependency_type": "required"},
        {"project_id": "L", "version_id": "l1", "dependency_type": "required"},
    ]);
    catalog.version("e1", "E", 1, "e.jar", needs);
    catalog.version("i1", "I", 1, "i.jar", json!([]));
    catalog.version("k1", "K", 1, "k.jar", json!([]));
    catalog.asked.clear();
    drop(catalog);
    let ids = ["E".to_string()];
    let plan = f
        .instances
        .plan_mods_install("fun", &ids, VersionType::Release);
    let plan = block_on(plan).unwrap();
    let mut added: Vec<&str> = plan.added.iter().map(|m| m.file.as_str()).collect();
    added.sort();
    assert_eq!(added, ["e.jar", "i.jar", "k.jar", "lib.jar"]);
    // `G` and `H` are not on Modrinth
    assert_eq!(plan.problems.len(), 2, "{:?}", plan.problems);
    let asked = &f.catalog.lock().unwrap().asked;
    let times = |part: &str| asked.iter().filter(|path| path.starts_with(part)).count();
    assert_eq!(
        (times("/versions?"), times("/projects?")),
        (1, 1),
        "{asked:?}"
    );
    assert_eq!(times("/version/"), 0, "{asked:?}");
}

#[test]
fn a_silent_modrinth_is_not_an_unknown_file() {
    use rmlib::extra::resman::mods::{FallbackPolicy, ModError, Priority, scan_priority_dir};

    let f = fixture("up_silent");
    let scan = |priority: &str| {
        let priority = Priority::parse(priority).unwrap();
        let found = scan_priority_dir(&f.mods, &priority, &FallbackPolicy::Placeholder);
        block_on(found).map(|mods| mods.into_iter().map(|m| m.id).collect::<Vec<_>>())
    };
    let known = || vec![Some("A".to_string()), Some("B".into()), None];
    assert_eq!(scan("modrinth").unwrap(), known());
    // One request for all versions, one for all projects
    assert_eq!(f.catalog.lock().unwrap().asked.len(), 2);
    f.catalog.lock().unwrap().down = Some("");
    assert!(matches!(scan("modrinth"), Err(ModError::Modrinth(_))));
    assert_eq!(scan("modrinth,local").unwrap(), [None, None, None]);

    #[cfg(feature = "resman-resourcepacks")]
    {
        use rmlib::extra::resman::resourcepacks::{self as packs, RpError};
        write_file(&f.tmp.join("packs/a.zip"), b"a");
        let from = packs::Priority::parse("modrinth").unwrap();
        let dir = f.tmp.join("packs");
        let found = packs::scan_priority_dir(&dir, &from, &packs::FallbackPolicy::Placeholder);
        assert!(matches!(block_on(found), Err(RpError::Modrinth(_))));
    }
    #[cfg(feature = "resman-shaders")]
    {
        use rmlib::extra::resman::shaders::{self, ShaderError};
        write_file(&f.tmp.join("shaders/a.zip"), b"a");
        let from = shaders::Priority::parse("modrinth").unwrap();
        let dir = f.tmp.join("shaders");
        let found = shaders::scan_priority_dir(&dir, &from, &shaders::FallbackPolicy::Placeholder);
        assert!(matches!(block_on(found), Err(ShaderError::Modrinth(_))));
    }
}

#[test]
fn plan_upgrades_checks_every_instance() {
    let tmp = tempfile::tempdir().unwrap();
    let instances = Instances::at(tmp.path().join("instances"));
    let fabric = InstanceConfig {
        version_id: Some("1.21.1".into()),
        fabric: Some("latest".into()),
        ..Default::default()
    };
    let plain = InstanceConfig {
        version_id: Some("1.21.1".into()),
        ..Default::default()
    };
    // Without jars nothing is asked of the network
    instances.create("a", &fabric).unwrap();
    instances.create("b", &plain).unwrap();
    let broken = instances.create("c", &fabric).unwrap();
    fs::write(broken.dir.join("rml.json"), "{").unwrap();
    instances.create("d", &fabric).unwrap();
    for concurrency in [0, 2, 10] {
        let plans =
            block_on(instances.plan_upgrades(&UpgradeOptions::default(), concurrency)).unwrap();
        let states: Vec<_> = plans
            .iter()
            .map(|(name, plan)| (name.as_str(), plan.is_ok()))
            .collect();
        assert_eq!(
            states,
            [("a", true), ("b", false), ("c", false), ("d", true)]
        );
    }
}
