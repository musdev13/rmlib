#![cfg(feature = "instances")]

mod common;

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use common::{HomeGuard, TempDir, write_file};
use rmlib::extra::instances::{
    Change, InstanceError, Instances, KEEP_AUTOMATIC, PlayOptions, SnapshotError, SnapshotEvent,
    SnapshotKind, Snapshots,
};
use rmlib::extra::profiles::InstanceConfig;

struct Fixture {
    instances: Instances,
    snapshots: Snapshots,
    dir: PathBuf,
    // The account directory of the real user must not be looked up
    _home: HomeGuard,
    #[cfg_attr(not(unix), allow(dead_code))]
    tmp: TempDir,
}

fn fixture(name: &str) -> Fixture {
    let tmp = TempDir::new(name);
    let home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let config = InstanceConfig {
        version_id: Some("1.21.1".into()),
        ..Default::default()
    };
    let dir = instances.create("fun", &config).unwrap().dir;
    for (path, content) in [
        ("mods/a.jar", "a"),
        ("mods/b.jar.disabled", "b"),
        ("config/sub/c.toml", "c"),
        ("resourcepacks/r.zip", "r"),
        ("shaderpacks/s/shader.fsh", "s"),
        ("options.txt", "fov:90"),
        ("saves/world/level.dat", "world"),
        ("logs/latest.log", "log"),
        ("screenshots/1.png", "png"),
    ] {
        write_file(&dir.join(path), content.as_bytes());
    }
    let snapshots = instances.snapshots("fun").unwrap();
    Fixture {
        instances,
        snapshots,
        dir,
        _home: home,
        tmp,
    }
}

fn read(dir: &Path, path: &str) -> Option<String> {
    fs::read_to_string(dir.join(path)).ok()
}

/// Changes something in every part that snapshots cover, and a world.
fn damage(dir: &Path) {
    fs::remove_file(dir.join("mods/a.jar")).unwrap();
    fs::rename(dir.join("mods/b.jar.disabled"), dir.join("mods/b.jar")).unwrap();
    fs::remove_dir_all(dir.join("config/sub")).unwrap();
    write_file(&dir.join("config/new/d.toml"), b"d");
    write_file(&dir.join("resourcepacks/r.zip"), b"changed");
    write_file(&dir.join("saves/world/level.dat"), b"played");
}

fn assert_original(dir: &Path) {
    assert_eq!(read(dir, "mods/a.jar").as_deref(), Some("a"));
    assert_eq!(read(dir, "mods/b.jar.disabled").as_deref(), Some("b"));
    assert!(!dir.join("mods/b.jar").exists());
    assert_eq!(read(dir, "config/sub/c.toml").as_deref(), Some("c"));
    assert!(!dir.join("config/new").exists());
    assert_eq!(read(dir, "resourcepacks/r.zip").as_deref(), Some("r"));
    assert_eq!(read(dir, "shaderpacks/s/shader.fsh").as_deref(), Some("s"));
}

fn objects(dir: &Path) -> usize {
    fs::read_dir(dir.join(".rml/snapshots/objects"))
        .into_iter()
        .flatten()
        .map(|group| fs::read_dir(group.unwrap().path()).unwrap().count())
        .sum()
}

#[test]
fn snapshot_and_rollback() {
    let f = fixture("snap_roundtrip");
    let first = f.snapshots.create(Some("good"), |_| {}).unwrap();
    assert_eq!(
        (first.id, first.kind, first.files),
        (1, SnapshotKind::Manual, 7)
    );
    assert_eq!(first.message.as_deref(), Some("good"));
    // Unchanged files are stored once
    let stored = objects(&f.dir);
    f.snapshots.create(None, |_| {}).unwrap();
    assert_eq!(objects(&f.dir), stored);

    damage(&f.dir);
    let plan = f.snapshots.plan_rollback(Some(1)).unwrap();
    for change in [
        Change::Add("mods/a.jar".into()),
        Change::Remove("mods/b.jar".into()),
        Change::Remove("config/new/d.toml".into()),
        Change::Replace("resourcepacks/r.zip".into()),
    ] {
        assert!(plan.changes.contains(&change), "{change:?}");
    }
    assert!(
        !plan
            .changes
            .iter()
            .any(|c| format!("{c:?}").contains("saves"))
    );
    let report = f.snapshots.rollback(1, |_| {}).unwrap();
    assert_eq!(report.changes.len(), plan.changes.len());
    assert_original(&f.dir);
    // Worlds are never touched
    assert_eq!(
        read(&f.dir, "saves/world/level.dat").as_deref(),
        Some("played")
    );
    assert!(!f.snapshots.pending());

    // The newest snapshot is the state before the rollback
    let newest = f.snapshots.plan_rollback(None).unwrap();
    assert_eq!(Some(newest.target.id), report.previous);
    assert_eq!(newest.target.kind, SnapshotKind::Auto);
    f.snapshots.rollback(newest.target.id, |_| {}).unwrap();
    assert_eq!(read(&f.dir, "config/new/d.toml").as_deref(), Some("d"));

    // Nothing to change: no new snapshot
    let count = f.snapshots.list().unwrap().len();
    let same = f.snapshots.rollback(newest.target.id, |_| {}).unwrap();
    assert_eq!((same.previous, same.changes.len()), (None, 0));
    assert_eq!(f.snapshots.list().unwrap().len(), count);
}

#[test]
fn tokens_and_worlds_are_not_stored() {
    let f = fixture("snap_private");
    let config = InstanceConfig {
        version_id: Some("1.21.1".into()),
        auth_path: Some(f.dir.join("config/auth")),
        ..Default::default()
    };
    let mut instance = f.instances.get("fun").unwrap();
    instance.config = config;
    f.instances.save(&instance).unwrap();
    write_file(&f.dir.join("config/auth/ms/Me.json"), b"SECRET");
    write_file(&f.dir.join("config/ely-site.json"), b"SECRET");
    f.snapshots.create(None, |_| {}).unwrap();
    let manifest = read(&f.dir, ".rml/snapshots/1.json").unwrap();
    for absent in [
        "config/auth/",
        "ely-site",
        "saves/",
        "logs/",
        "screenshots/",
    ] {
        assert!(!manifest.contains(absent), "{absent}");
    }
    f.snapshots.create(None, |_| {}).unwrap();
    f.snapshots.rollback(1, |_| {}).unwrap();
    assert_eq!(
        read(&f.dir, "config/auth/ms/Me.json").as_deref(),
        Some("SECRET")
    );
    assert_eq!(
        read(&f.dir, "config/ely-site.json").as_deref(),
        Some("SECRET")
    );
}

#[test]
fn damaged_snapshots_change_nothing() {
    let f = fixture("snap_damaged");
    f.snapshots.create(None, |_| {}).unwrap();
    damage(&f.dir);
    let manifest: serde_json::Value =
        serde_json::from_str(&read(&f.dir, ".rml/snapshots/1.json").unwrap()).unwrap();
    let hash = manifest["files"]["shaderpacks/s/shader.fsh"]["sha256"]
        .as_str()
        .unwrap()
        .to_string();
    let object = f
        .dir
        .join(".rml/snapshots/objects")
        .join(&hash[..2])
        .join(&hash);
    fs::write(object, b"bitrot").unwrap();

    let error = f.snapshots.rollback(1, |_| {}).unwrap_err();
    assert!(
        matches!(&error, SnapshotError::Corrupt { files, .. } if files == &["shaderpacks/s/shader.fsh"]),
        "{error}"
    );
    assert!(!f.dir.join("mods/a.jar").exists());
    assert_eq!(f.snapshots.list().unwrap().len(), 1);
    assert!(!f.snapshots.pending());
}

#[test]
fn unsafe_paths_in_a_manifest_are_refused() {
    let f = fixture("snap_unsafe");
    f.snapshots.create(None, |_| {}).unwrap();
    let original = read(&f.dir, ".rml/snapshots/1.json").unwrap();
    for bad in [
        "../escape",
        "saves/world/level.dat",
        "mods/../../x",
        "/etc/x",
        "rml.json/x",
        "options/../../x.txt",
        ".rml/snapshots/journal.json",
    ] {
        let changed = original.replace("mods/a.jar", bad);
        fs::write(f.dir.join(".rml/snapshots/1.json"), changed).unwrap();
        let error = f.snapshots.rollback(1, |_| {}).unwrap_err();
        assert!(
            matches!(error, SnapshotError::Invalid { .. }),
            "{bad}: {error}"
        );
    }
}

#[test]
fn files_of_a_modpack_are_covered() {
    let f = fixture("snap_pack");
    let list = |other: &str| {
        // The SHA-1 of `2`
        let sha1 = "da4b9237bacccdf19c0760cab7aec4a8359010b0";
        let list = format!(
            r#"{{"files": [{{"path": "mods/a.jar"}}, {{"path": "book/{other}", "sha1": "{sha1}"}},
                    {{"path": "book/own.json", "sha1": "{sha1}"}}],
                "overrides": {{"kubejs/main.js": "", "saves/world/level.dat": "", "../x": ""}}}}"#
        );
        write_file(&f.dir.join("rml-pack.json"), list.as_bytes());
    };
    list("1.json");
    for path in ["kubejs/main.js", "scripts/a.zs", "book/1.json", "book/mine"] {
        write_file(&f.dir.join(path), b"1");
    }
    let id = f.snapshots.create(None, |_| {}).unwrap().id;

    damage(&f.dir);
    fs::remove_file(f.dir.join("kubejs/main.js")).unwrap();
    fs::remove_file(f.dir.join("book/1.json")).unwrap();
    write_file(&f.dir.join("book/2.json"), b"2");
    write_file(&f.dir.join("book/own.json"), b"own");
    write_file(&f.dir.join("book/mine"), b"changed");
    list("2.json");
    f.snapshots.rollback(id, |_| {}).unwrap();
    assert_original(&f.dir);
    assert_eq!(read(&f.dir, "kubejs/main.js").as_deref(), Some("1"));
    assert_eq!(read(&f.dir, "book/1.json").as_deref(), Some("1"));
    assert!(!f.dir.join("book/2.json").exists());
    // Not from the pack, and a world
    assert_eq!(read(&f.dir, "book/own.json").as_deref(), Some("own"));
    assert_eq!(read(&f.dir, "book/mine").as_deref(), Some("changed"));
    let world = read(&f.dir, "saves/world/level.dat");
    assert_eq!(world.as_deref(), Some("played"));
}

#[test]
fn an_old_snapshot_does_not_remove_what_it_could_not_hold() {
    let f = fixture("snap_old");
    f.snapshots.create(None, |_| {}).unwrap();
    let path = f.dir.join(".rml/snapshots/1.json");
    let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("coverage").unwrap();
    fs::write(&path, old.to_string()).unwrap();

    damage(&f.dir);
    write_file(&f.dir.join("kubejs/main.js"), b"1");
    write_file(
        &f.dir.join("rml-pack.json"),
        br#"{"files": [], "overrides": {"book/1.json": ""}}"#,
    );
    write_file(&f.dir.join("book/1.json"), b"1");
    f.snapshots.rollback(1, |_| {}).unwrap();
    assert_original(&f.dir);
    for path in ["kubejs/main.js", "rml-pack.json", "book/1.json"] {
        assert!(f.dir.join(path).is_file(), "{path}");
    }
}

/// A panic half way stands for a killed process: nothing gets to clean up.
fn crash_rollback(snapshots: &Snapshots, id: u64, after: usize) {
    let crash = catch_unwind(AssertUnwindSafe(|| {
        let steps = std::cell::Cell::new(0);
        let _ = snapshots.rollback(id, |event| {
            if matches!(event, SnapshotEvent::Restoring(_)) {
                steps.set(steps.get() + 1);
                assert!(steps.get() <= after, "crash");
            }
        });
    }));
    assert!(crash.is_err());
}

#[test]
fn interrupted_rollback_is_recovered() {
    let f = fixture("snap_crash");
    f.snapshots.create(None, |_| {}).unwrap();
    damage(&f.dir);
    crash_rollback(&f.snapshots, 1, 2);
    assert!(f.snapshots.pending());

    // The game must not start on a half restored instance
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut offline = PlayOptions::default();
    offline.offline = true;
    let error = runtime
        .block_on(f.instances.prepare("fun", &offline, |_| {}))
        .unwrap_err();
    assert!(matches!(error, InstanceError::Interrupted(_)), "{error}");

    let restored = f.snapshots.recover(|_| {}).unwrap();
    assert_eq!(restored, Some(2));
    assert!(!f.snapshots.pending());
    // The state from before the rollback, damage included
    assert!(!f.dir.join("mods/a.jar").exists());
    assert_eq!(read(&f.dir, "mods/b.jar").as_deref(), Some("b"));
    assert_eq!(read(&f.dir, "config/new/d.toml").as_deref(), Some("d"));
    assert_eq!(
        read(&f.dir, "resourcepacks/r.zip").as_deref(),
        Some("changed")
    );
}

#[test]
fn any_next_operation_recovers_first() {
    let f = fixture("snap_crash_next");
    f.snapshots.create(None, |_| {}).unwrap();
    damage(&f.dir);
    crash_rollback(&f.snapshots, 1, 3);
    let events = std::sync::Mutex::new(Vec::new());
    f.snapshots
        .create(None, |e| events.lock().unwrap().push(format!("{e:?}")))
        .unwrap();
    assert!(events.lock().unwrap().contains(&"Recovered(2)".to_string()));
    assert!(!f.snapshots.pending());
    f.snapshots.rollback(1, |_| {}).unwrap();
    assert_original(&f.dir);
}

#[cfg(unix)]
#[test]
fn failed_rollback_restores_the_previous_state() {
    use std::os::unix::fs::PermissionsExt;

    let f = fixture("snap_fail");
    f.snapshots.create(None, |_| {}).unwrap();
    damage(&f.dir);
    write_file(&f.dir.join("shaderpacks/s/shader.fsh"), b"edited");
    let locked = f.dir.join("shaderpacks/s");
    let set = |mode| fs::set_permissions(&locked, fs::Permissions::from_mode(mode)).unwrap();
    set(0o555);
    // Root ignores the permissions, and nothing fails then
    if fs::write(locked.join("probe"), b"").is_ok() {
        set(0o755);
        return;
    }
    let error = f.snapshots.rollback(1, |_| {}).unwrap_err();
    set(0o755);
    assert!(matches!(error, SnapshotError::RolledBack(_)), "{error}");
    assert!(!f.snapshots.pending());
    assert!(!f.dir.join("mods/a.jar").exists());
    assert_eq!(read(&f.dir, "mods/b.jar").as_deref(), Some("b"));
    assert_eq!(read(&f.dir, "config/new/d.toml").as_deref(), Some("d"));
    assert!(!f.dir.join("config/sub").exists());
    assert_eq!(
        read(&f.dir, "resourcepacks/r.zip").as_deref(),
        Some("changed")
    );
    assert_eq!(
        read(&f.dir, "shaderpacks/s/shader.fsh").as_deref(),
        Some("edited")
    );
}

#[cfg(unix)]
#[test]
fn links_are_never_followed() {
    use std::os::unix::fs::symlink;

    let f = fixture("snap_links");
    let outside = f.tmp.join("outside");
    write_file(&outside.join("shared.jar"), b"shared");
    write_file(&outside.join("file"), b"outside");
    symlink(outside.join("file"), f.dir.join("config/link")).unwrap();
    f.snapshots.create(None, |_| {}).unwrap();

    // `mods` becomes a link out of the instance, a config link becomes a file
    fs::remove_dir_all(f.dir.join("mods")).unwrap();
    symlink(&outside, f.dir.join("mods")).unwrap();
    fs::remove_file(f.dir.join("config/link")).unwrap();
    write_file(&f.dir.join("config/link"), b"plain");
    let second = f.snapshots.create(None, |_| {}).unwrap();
    f.snapshots.rollback(1, |_| {}).unwrap();
    assert!(!f.dir.join("mods").is_symlink());
    assert_eq!(read(&f.dir, "mods/a.jar").as_deref(), Some("a"));
    assert_eq!(
        fs::read_link(f.dir.join("config/link")).unwrap(),
        outside.join("file")
    );

    f.snapshots.rollback(second.id, |_| {}).unwrap();
    assert!(f.dir.join("mods").is_symlink());
    assert_eq!(read(&f.dir, "config/link").as_deref(), Some("plain"));
    assert_eq!(read(&outside, "shared.jar").as_deref(), Some("shared"));
    assert_eq!(read(&outside, "file").as_deref(), Some("outside"));
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 2);
}

#[test]
fn automatic_snapshots_are_pruned_and_deletion_frees_files() {
    let f = fixture("snap_prune");
    let manual = f.snapshots.create(Some("keep"), |_| {}).unwrap();
    for i in 0..KEEP_AUTOMATIC + 3 {
        write_file(&f.dir.join("options.txt"), format!("fov:{i}").as_bytes());
        f.snapshots.rollback(manual.id, |_| {}).unwrap();
    }
    let all = f.snapshots.list().unwrap();
    assert_eq!(all.len(), KEEP_AUTOMATIC + 1);
    assert_eq!(all[0].id, manual.id);

    let with_all = objects(&f.dir);
    let last = all.last().unwrap().id;
    f.snapshots.delete(last, |_| {}).unwrap();
    assert_eq!(objects(&f.dir), with_all - 1);
    assert!(matches!(
        f.snapshots.delete(last, |_| {}),
        Err(SnapshotError::NotFound(_))
    ));
    // Ids are not used again
    assert!(f.snapshots.create(None, |_| {}).unwrap().id > last);
    f.snapshots.rollback(manual.id, |_| {}).unwrap();
}

#[test]
fn clones_keep_their_history_and_deletion_removes_it() {
    let f = fixture("snap_clone");
    f.snapshots.create(None, |_| {}).unwrap();
    f.instances.clone_instance("fun", "copy").unwrap();
    assert_eq!(f.instances.names().unwrap(), ["copy", "fun"]);
    assert_eq!(
        f.instances.snapshots("copy").unwrap().list().unwrap().len(),
        1
    );
    f.instances.delete("fun").unwrap();
    assert!(matches!(
        f.instances.snapshots("fun"),
        Err(SnapshotError::Instance(InstanceError::NotFound(_)))
    ));
}

#[test]
fn an_unreadable_manifest_hides_no_other_snapshot() {
    let f = fixture("snap_unreadable");
    f.snapshots.create(None, |_| {}).unwrap();
    write_file(&f.dir.join("mods/a.jar"), b"second");
    f.snapshots.create(None, |_| {}).unwrap();
    write_file(&f.dir.join(".rml/snapshots/1.json"), b"{");
    let listed = || -> Vec<u64> { f.snapshots.list().unwrap().iter().map(|s| s.id).collect() };
    assert_eq!(listed(), [2]);
    assert!(f.snapshots.plan_rollback(Some(1)).is_err());
    assert!(f.snapshots.rollback(1, |_| {}).is_err());
    assert_eq!(read(&f.dir, "mods/a.jar").as_deref(), Some("second"));

    // Nothing that it might need is removed, by pruning or by deleting another
    let stored = objects(&f.dir);
    f.snapshots.delete(2, |_| {}).unwrap();
    assert_eq!(objects(&f.dir), stored);
    f.snapshots.create(None, |_| {}).unwrap();
    for number in 0..KEEP_AUTOMATIC + 2 {
        write_file(&f.dir.join("mods/a.jar"), number.to_string().as_bytes());
        f.snapshots.rollback(3, |_| {}).unwrap();
    }
    assert!(objects(&f.dir) > stored + KEEP_AUTOMATIC);
    assert!(f.dir.join(".rml/snapshots/1.json").is_file());
    let kinds = f.snapshots.list().unwrap();
    let automatic = kinds.iter().filter(|s| s.kind == SnapshotKind::Auto);
    assert_eq!(automatic.count(), KEEP_AUTOMATIC);

    // Without it the files of no snapshot go
    f.snapshots.delete(1, |_| {}).unwrap();
    assert!(objects(&f.dir) < stored + KEEP_AUTOMATIC + 2);
}
