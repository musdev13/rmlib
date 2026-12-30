#![cfg(feature = "resman-worlds")]

mod common;

use std::cell::RefCell;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use common::TempDir;
use rmlib::core::cancellation::CancellationToken;
#[cfg(feature = "instances")]
use rmlib::extra::instances::Instances;
#[cfg(feature = "instances")]
use rmlib::extra::profiles::InstanceConfig;
use rmlib::extra::resman::worlds::{
    BackupOptions, BackupReason, RestoreOptions, WorldError, WorldProgress, Worlds,
};

fn world(tmp: &TempDir, name: &str) {
    tmp.write(&format!("saves/{name}/level.dat"), b"level one");
    tmp.write(&format!("saves/{name}/region/r.0.0.mca"), &[7; 100_000]);
    tmp.write(&format!("saves/{name}/session.lock"), b"lock");
    fs::create_dir_all(tmp.join(&format!("saves/{name}/poi"))).unwrap();
}

fn read(tmp: &TempDir, path: &str) -> String {
    fs::read_to_string(tmp.join(path)).unwrap()
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map(|d| {
            d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    // Lock files stay
    names.retain(|n| !n.ends_with("lock"));
    names.sort();
    names
}

fn manual() -> BackupOptions {
    BackupOptions::default()
}

fn replace() -> RestoreOptions {
    let mut options = RestoreOptions::default();
    options.replace = true;
    options
}

#[test]
fn backup_list_and_restore() {
    let tmp = TempDir::new("w_round");
    world(&tmp, "Мир 1");
    tmp.write("saves/not-a-world/file", b"");
    let worlds = Worlds::at(tmp.path());
    assert_eq!(worlds.names().unwrap(), ["Мир 1"]);
    let made = worlds.backup("Мир 1", &manual()).unwrap();
    assert_eq!(made.reason, BackupReason::Manual);
    assert!(made.path.starts_with(tmp.join("rml-backups/worlds/Мир 1")));
    assert_eq!(entries(made.path.parent().unwrap()).len(), 1);
    let listed = worlds.list().unwrap();
    assert_eq!(
        (listed[0].backups, listed[0].in_use, listed[0].size),
        (1, false, 100_009)
    );

    // Under another name nothing is replaced
    let mut as_copy = RestoreOptions::default();
    as_copy.as_name = Some("copy".into());
    let restored = worlds.restore("Мир 1", &as_copy).unwrap();
    assert!(restored.replaced.is_none());
    assert_eq!(read(&tmp, "saves/copy/level.dat"), "level one");
    assert!(tmp.join("saves/copy/poi").is_dir());
    assert!(!tmp.join("saves/copy/session.lock").exists());

    tmp.write("saves/Мир 1/level.dat", b"level two");
    tmp.write("saves/Мир 1/newer", b"x");
    assert!(matches!(
        worlds.restore("Мир 1", &RestoreOptions::default()),
        Err(WorldError::Exists(_))
    ));
    assert_eq!(read(&tmp, "saves/Мир 1/level.dat"), "level two");

    let restored = worlds.restore("Мир 1", &replace()).unwrap();
    assert_eq!(restored.from.id, made.id);
    assert_eq!(read(&tmp, "saves/Мир 1/level.dat"), "level one");
    assert!(!tmp.join("saves/Мир 1/newer").exists());
    assert_eq!(
        entries(&tmp.join("saves")),
        ["copy", "not-a-world", "Мир 1"]
    );

    // The replaced world is kept, and is not what "newest" means
    let safety = restored.replaced.unwrap();
    assert_eq!(safety.reason, BackupReason::Restore);
    assert_eq!(worlds.find_backup("Мир 1", None).unwrap().id, made.id);
    let mut undo = replace();
    undo.backup = Some(safety.id);
    worlds.restore("Мир 1", &undo).unwrap();
    assert_eq!(read(&tmp, "saves/Мир 1/level.dat"), "level two");
    assert_eq!(read(&tmp, "saves/Мир 1/newer"), "x");

    // A deleted world comes back without any confirmation
    fs::remove_dir_all(tmp.join("saves/Мир 1")).unwrap();
    assert_eq!(worlds.backed_up_names().unwrap(), ["Мир 1"]);
    worlds.restore("Мир 1", &RestoreOptions::default()).unwrap();
}

#[test]
fn names_cannot_leave_saves() {
    let tmp = TempDir::new("w_names");
    world(&tmp, "w");
    let worlds = Worlds::at(tmp.path());
    for bad in ["", ".", "..", "a/b", "a\\b", ".rml-old-x"] {
        assert!(matches!(
            worlds.backup(bad, &manual()),
            Err(WorldError::InvalidName(_))
        ));
        assert!(worlds.backups(bad).is_err(), "{bad}");
    }
    assert!(matches!(
        worlds.backup("none", &manual()),
        Err(WorldError::NotFound(_))
    ));
    assert!(matches!(
        worlds.restore("w", &RestoreOptions::default()),
        Err(WorldError::BackupNotFound { .. })
    ));
    worlds.backup("w", &manual()).unwrap();
    let mut options = RestoreOptions::default();
    options.as_name = Some("../out".into());
    assert!(matches!(
        worlds.restore("w", &options),
        Err(WorldError::InvalidName(_))
    ));
}

#[test]
fn old_backups_are_removed_by_age() {
    let tmp = TempDir::new("w_age");
    world(&tmp, "w");
    let worlds = Worlds::at(tmp.path());
    let mut update = manual();
    update.reason = BackupReason::Update;
    let old = worlds.backup("w", &update).unwrap();
    let manual = worlds.backup("w", &manual()).unwrap();
    let age = Duration::from_secs(3);
    std::thread::sleep(age);
    let new = worlds.backup("w", &update).unwrap();

    let reason = Some(BackupReason::Update);
    let day = Duration::from_secs(24 * 3600);
    assert!(worlds.remove_older("w", day, reason).unwrap().is_empty());
    assert_eq!(worlds.remove_older("w", age, reason).unwrap(), [old.path]);
    assert!(manual.path.is_file() && new.path.is_file());
    let rest = worlds.remove_older("w", Duration::ZERO, None).unwrap();
    assert_eq!(rest, [new.path, manual.path]);
}

#[test]
fn rotation_keeps_other_files_and_worlds() {
    let tmp = TempDir::new("w_rotate");
    world(&tmp, "a");
    world(&tmp, "b");
    let worlds = Worlds::at(tmp.path());
    let ids: Vec<_> = (0..3)
        .map(|_| worlds.backup("a", &manual()).unwrap().id)
        .collect();
    worlds.backup("b", &manual()).unwrap();
    let dir = worlds.backup_dir("a").unwrap();
    // A file of the user, and a backup of another world put there
    tmp.write("rml-backups/worlds/a/mine.zip", b"not a zip");
    let foreign = worlds.backups("b").unwrap()[0].path.clone();
    fs::copy(&foreign, dir.join("foreign.zip")).unwrap();
    let mut launch = manual();
    launch.reason = BackupReason::Launch;
    let auto_old = worlds.backup("a", &launch).unwrap();
    let auto_new = worlds.backup("a", &launch).unwrap();

    let removed = worlds.rotate("a", 1, Some(BackupReason::Launch)).unwrap();
    assert_eq!(removed, [auto_old.path]);
    assert_eq!(worlds.backups("a").unwrap().len(), 4);

    let removed = worlds.rotate("a", 2, None).unwrap();
    assert_eq!(removed.len(), 2);
    let left: Vec<_> = worlds
        .backups("a")
        .unwrap()
        .iter()
        .map(|b| b.id.clone())
        .collect();
    assert_eq!(left, [auto_new.id, ids[2].clone()]);
    assert!(dir.join("mine.zip").is_file() && dir.join("foreign.zip").is_file());
    assert_eq!(worlds.backups("b").unwrap().len(), 1);
    // At least one stays
    worlds.rotate("a", 0, None).unwrap();
    assert_eq!(worlds.backups("a").unwrap().len(), 1);
}

#[test]
fn unchanged_worlds_are_not_backed_up_again() {
    let tmp = TempDir::new("w_same");
    world(&tmp, "w");
    let worlds = Worlds::at(tmp.path());
    assert!(worlds.backup_if_changed("w", &manual()).unwrap().is_some());
    // The lock file is rewritten by every launch
    tmp.write("saves/w/session.lock", b"other");
    assert!(worlds.backup_if_changed("w", &manual()).unwrap().is_none());
    tmp.write("saves/w/level.dat", b"level number two");
    let second = worlds.backup_if_changed("w", &manual()).unwrap().unwrap();
    // A damaged newest archive does not count
    let bytes = fs::read(&second.path).unwrap();
    fs::write(&second.path, &bytes[..bytes.len() / 2]).unwrap();
    assert!(worlds.backup_if_changed("w", &manual()).unwrap().is_some());
}

/// A backup whose manifest says it is good, with one hostile entry.
fn forged(tmp: &TempDir, entry: &str, symlink: bool, declared: u64) {
    let dir = tmp.join("rml-backups/worlds/w");
    fs::create_dir_all(&dir).unwrap();
    let mut zip = zip::ZipWriter::new(File::create(dir.join("evil.zip")).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("rml-backup.json", options).unwrap();
    write!(
        zip,
        r#"{{"format":1,"world":"w","created_ms":1,"reason":"manual","fingerprint":"","files":1,"bytes":{declared}}}"#
    )
    .unwrap();
    if symlink {
        zip.add_symlink(entry, "/etc", options).unwrap();
    } else {
        zip.start_file(entry, options).unwrap();
        zip.write_all(b"evil").unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn hostile_archives_are_refused_and_nothing_changes() {
    for (entry, symlink, declared) in [
        ("world/../../escaped", false, 4),
        ("world/a/../../../escaped", false, 4),
        ("/etc/escaped", false, 4),
        ("elsewhere/escaped", false, 4),
        ("world//escaped", false, 4),
        ("world/a\\..\\..\\escaped", false, 4),
        ("world/link", true, 4),
        // Sizes that do not match, or are absurd
        ("world/level.dat", false, 2),
        ("world/level.dat", false, 9),
        ("world/level.dat", false, u64::MAX),
    ] {
        let tmp = TempDir::new("w_evil");
        world(&tmp, "w");
        forged(&tmp, entry, symlink, declared);
        let result = Worlds::at(tmp.path()).restore("w", &replace());
        assert!(
            matches!(result, Err(WorldError::Corrupt { .. })),
            "{entry} {declared}: {result:?}"
        );
        assert_eq!(read(&tmp, "saves/w/level.dat"), "level one");
        assert_eq!(entries(&tmp.join("saves")), ["w"]);
        assert!(!tmp.join("escaped").exists() && !tmp.join("saves/escaped").exists());
        // Refused before anything is backed up
        assert_eq!(entries(&tmp.join("rml-backups/worlds/w")), ["evil.zip"]);
    }
}

#[test]
fn a_damaged_archive_leaves_the_world() {
    let tmp = TempDir::new("w_damaged");
    world(&tmp, "w");
    let worlds = Worlds::at(tmp.path());
    let made = worlds.backup("w", &manual()).unwrap();
    let good = fs::read(&made.path).unwrap();
    // A flipped byte in the data of an entry fails its CRC or its stream
    let mut bad = good.clone();
    let at = zip::ZipArchive::new(std::io::Cursor::new(&good))
        .unwrap()
        .by_name("world/level.dat")
        .unwrap()
        .data_start()
        .unwrap() as usize;
    bad[at + 2] ^= 0x55;
    // Cut short, or with changed data
    for bytes in [bad, good[..good.len() - 30].to_vec()] {
        fs::write(&made.path, bytes).unwrap();
        let mut options = replace();
        options.backup = Some(made.id.clone());
        let result = worlds.restore("w", &options);
        assert!(
            matches!(
                result,
                Err(WorldError::Corrupt { .. } | WorldError::BackupNotFound { .. })
            ),
            "{result:?}"
        );
        assert_eq!(entries(&tmp.join("saves")), ["w"]);
        assert_eq!(read(&tmp, "saves/w/level.dat"), "level one");
    }
}

#[cfg(unix)]
#[test]
fn a_failed_safety_backup_leaves_the_world() {
    let tmp = TempDir::new("w_safety");
    world(&tmp, "w");
    let worlds = Worlds::at(tmp.path());
    worlds.backup("w", &manual()).unwrap();
    tmp.write("saves/w/level.dat", b"current");
    // A name that is not Unicode cannot be backed up
    use std::os::unix::ffi::OsStrExt;
    let odd = tmp
        .join("saves/w")
        .join(std::ffi::OsStr::from_bytes(b"\xff"));
    // Some file systems refuse such names
    if fs::write(&odd, "x").is_err() {
        return;
    }
    assert!(worlds.restore("w", &replace()).is_err());
    assert_eq!(read(&tmp, "saves/w/level.dat"), "current");
    assert_eq!(entries(&tmp.join("saves")), ["w"]);
}

#[cfg(unix)]
#[test]
fn links_are_not_followed() {
    use std::os::unix::fs::symlink;
    let tmp = TempDir::new("w_links");
    world(&tmp, "w");
    tmp.write("outside/secret", b"x");
    symlink(tmp.join("outside"), tmp.join("saves/w/extra")).unwrap();
    let worlds = Worlds::at(tmp.path());
    let made = worlds.backup("w", &manual()).unwrap();
    assert_eq!(made.skipped, [tmp.join("saves/w/extra")]);

    // A linked world is backed up, but never replaced
    symlink(tmp.join("saves/w"), tmp.join("saves/linked")).unwrap();
    worlds.backup("linked", &manual()).unwrap();
    assert!(matches!(
        worlds.restore("linked", &replace()),
        Err(WorldError::Symlink(_))
    ));
    assert!(tmp.join("saves/linked").is_symlink());
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn the_world_a_game_has_open_is_known() {
    let tmp = TempDir::new("w_opened");
    let worlds = Worlds::at(tmp.path());
    assert_eq!(worlds.opened(), None);
    for name in ["a", "Мир (1)", "z"] {
        world(&tmp, name);
    }
    fs::create_dir_all(tmp.join("saves/no lock")).unwrap();
    assert_eq!(worlds.opened(), None);
    let open = |name: &str| {
        let path = tmp.join(&format!("saves/{name}/session.lock"));
        let file = File::options().write(true).open(path).unwrap();
        lock_as_java(&file);
        file
    };
    for name in ["Мир (1)", "a"] {
        let game = open(name);
        assert_eq!(worlds.opened().as_deref(), Some(name));
        drop(game);
        assert_eq!(worlds.opened(), None);
    }
    // Looking takes no lock that a game could run into
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| (0..200).for_each(|_| drop(worlds.opened())));
        }
        (0..500).for_each(|_| drop(open("a")));
    });
}

#[cfg(windows)]
fn lock_as_java(file: &File) {
    file.try_lock().unwrap();
}

/// An OFD lock also conflicts within this process.
#[cfg(target_os = "linux")]
fn lock_as_java(file: &File) {
    use std::os::fd::AsRawFd;
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = libc::F_WRLCK as _;
    let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_OFD_SETLK, &lock) };
    assert_eq!(result, 0);
}

#[cfg(target_os = "linux")]
#[test]
fn a_world_in_use_needs_force() {
    use std::os::fd::AsRawFd;
    let tmp = TempDir::new("w_in_use");
    world(&tmp, "w");
    let worlds = Worlds::at(tmp.path());
    worlds.backup("w", &manual()).unwrap();
    let file = File::options()
        .write(true)
        .open(tmp.join("saves/w/session.lock"))
        .unwrap();
    // The kind of lock Java takes; an OFD lock also conflicts within this process
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = libc::F_WRLCK as _;
    assert_eq!(
        unsafe { libc::fcntl(file.as_raw_fd(), libc::F_OFD_SETLK, &lock) },
        0
    );
    assert!(worlds.list().unwrap()[0].in_use);
    assert!(matches!(
        worlds.backup("w", &manual()),
        Err(WorldError::InUse(_))
    ));
    assert!(matches!(
        worlds.restore("w", &replace()),
        Err(WorldError::InUse(_))
    ));
    let mut forced = manual();
    forced.force = true;
    worlds.backup("w", &forced).unwrap();
    drop(file);
    assert!(!worlds.list().unwrap()[0].in_use);
    worlds.backup("w", &manual()).unwrap();
}

#[cfg(feature = "instances")]
#[test]
fn the_setting_is_an_extra_key_of_rml_json() {
    let tmp = TempDir::new("w_setting");
    let instances = Instances::at(tmp.path());
    let config = InstanceConfig {
        version_id: Some("1.21".into()),
        ..Default::default()
    };
    instances.create("fun", &config).unwrap();
    assert_eq!(instances.world_backup_keep("fun").unwrap(), None);
    instances.set_world_backup_keep("fun", Some(3)).unwrap();
    assert!(instances.set_world_backup_keep("fun", Some(0)).is_err());

    // Kept by an edit and a copy
    let mut fun = instances.get("fun").unwrap();
    fun.config.ram = Some("3G".into());
    instances.save(&fun).unwrap();
    instances.clone_instance("fun", "two").unwrap();
    for name in ["fun", "two"] {
        assert_eq!(instances.world_backup_keep(name).unwrap(), Some(3));
    }
    instances.set_world_backup_keep("fun", None).unwrap();
    assert_eq!(instances.world_backup_keep("fun").unwrap(), None);
    assert_eq!(instances.get("fun").unwrap().config, fun.config);
    tmp.write("fun/rml.json", br#"{"world_backup_keep":"many"}"#);
    assert!(instances.world_backup_keep("fun").is_err());
}

#[test]
fn stale_leftovers_are_removed_but_never_a_running_ones() {
    let tmp = TempDir::new("w_stale");
    world(&tmp, "w");
    let worlds = Worlds::at(tmp.path());
    worlds.backup("w", &manual()).unwrap();
    let partial = tmp.write("rml-backups/worlds/w/.partial-abc123", b"half");
    let staging = tmp.write("saves/.rml-restore-abc123/world/level.dat", b"copy");
    let other = tmp.write("saves/.rml-restore-mine/notes.txt", b"not unpacked by rml");

    // An operation of another process is running
    let running = |path: &str| {
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(tmp.join(path))
            .unwrap();
        file.lock_shared().unwrap();
        file
    };
    let saves = running("saves/.rml-lock");
    let backups = running("rml-backups/worlds/.lock");
    assert!(worlds.recover().is_empty());
    assert!(partial.is_file() && staging.is_file());
    drop((saves, backups));

    let recovery = worlds.recover();
    assert_eq!(recovery.removed.len(), 2, "{recovery:?}");
    assert!(!partial.exists() && !staging.exists());
    assert!(other.is_file());
    assert_eq!(worlds.backups("w").unwrap().len(), 1);
}

#[test]
fn a_replaced_world_is_deleted_only_if_a_backup_has_it() {
    let tmp = TempDir::new("w_aside");
    world(&tmp, "w");
    let worlds = Worlds::at(tmp.path());
    // A world that no backup holds, while another one has its name
    let only = tmp.write("saves/.rml-old-aaaaaa/w/level.dat", b"only copy");
    let recovery = worlds.recover();
    assert_eq!(recovery.kept, [only.parent().unwrap()]);
    assert!(only.is_file());
    fs::remove_dir_all(tmp.join("saves/.rml-old-aaaaaa")).unwrap();

    // Left behind although the swap was done
    worlds.backup("w", &manual()).unwrap();
    fs::create_dir(tmp.join("saves/.rml-old-bbbbbb")).unwrap();
    fs::rename(tmp.join("saves/w"), tmp.join("saves/.rml-old-bbbbbb/w")).unwrap();
    tmp.write("saves/w/level.dat", b"restored");
    let recovery = worlds.recover();
    assert!(recovery.restored.is_empty() && recovery.kept.is_empty());
    assert!(!tmp.join("saves/.rml-old-bbbbbb").exists());
    assert_eq!(read(&tmp, "saves/w/level.dat"), "restored");
}

#[test]
fn backups_and_restores_have_progress_and_can_be_cancelled() {
    let tmp = TempDir::new("w_progress");
    world(&tmp, "w");
    tmp.write("saves/w/region/r.1.0.mca", &[8; 900_000]);
    let worlds = Worlds::at(tmp.path());
    let token = CancellationToken::new();
    let told = RefCell::new(Vec::new());
    let tell = |p: WorldProgress| told.borrow_mut().push((p.done, p.total));
    // Goes up to the end in many steps
    let check = |size: u64| {
        let told = told.take();
        assert!(told.len() > 10, "{told:?}");
        assert!(told.windows(2).all(|w| w[0].0 < w[1].0), "{told:?}");
        assert!(told.iter().all(|t| t.1 == size), "{told:?}");
        assert_eq!(told.last(), Some(&(size, size)));
    };
    let size = 9 + 100_000 + 900_000;

    worlds
        .backup_with_cancel("w", &manual(), &token, tell)
        .unwrap();
    check(2 * size);
    let same = worlds.backup_if_changed_with_cancel("w", &manual(), &token, tell);
    assert!(same.unwrap().is_none() && told.borrow().is_empty());
    tmp.write("saves/w/level.dat", b"level two");
    // Unpacks the old one, then backs up the one that is replaced
    worlds
        .restore_with_cancel("w", &replace(), &token, tell)
        .unwrap();
    check(3 * size);
    assert_eq!(read(&tmp, "saves/w/level.dat"), "level one");

    let before = entries(&tmp.join("rml-backups/worlds/w"));
    tmp.write("saves/w/level.dat", b"level new");
    for percent in [0, 30, 70, 100] {
        let token = CancellationToken::new();
        let end = |p: WorldProgress| {
            if p.percent() >= percent {
                token.cancel();
            }
        };
        let backup = worlds.backup_with_cancel("w", &manual(), &token, end);
        assert!(matches!(backup, Err(WorldError::Cancelled)), "{percent}");
        let token = CancellationToken::new();
        let end = |p: WorldProgress| {
            if p.percent() >= percent {
                token.cancel();
            }
        };
        let restore = worlds.restore_with_cancel("w", &replace(), &token, end);
        assert!(matches!(restore, Err(WorldError::Cancelled)), "{percent}");
    }
    assert_eq!(read(&tmp, "saves/w/level.dat"), "level new");
    assert_eq!(entries(&tmp.join("saves")), ["w"]);
    assert_eq!(entries(&tmp.join("rml-backups/worlds/w")), before);
}

#[test]
fn a_file_that_is_being_written_is_backed_up_whole() {
    let tmp = TempDir::new("w_open");
    world(&tmp, "w");
    let worlds = Worlds::at(tmp.path());
    let mut file = File::create(tmp.join("saves/w/region.mca")).unwrap();
    file.write_all(&[1; 8192]).unwrap();
    worlds.backup("w", &manual()).unwrap();
    drop(file);
    let mut copy = replace();
    copy.as_name = Some("copy".into());
    worlds.restore("w", &copy).unwrap();
    let size = fs::metadata(tmp.join("saves/copy/region.mca"))
        .unwrap()
        .len();
    assert_eq!(size, 8192);
}

#[test]
fn a_change_during_a_backup_is_told() {
    let tmp = TempDir::new("w_changed");
    world(&tmp, "w");
    let worlds = Worlds::at(tmp.path());
    let last = tmp.join("saves/w/zzz.dat");
    let mut forced = manual();
    forced.force = true;
    let changes: [&dyn Fn(); 2] = [&|| fs::write(&last, "longer than before").unwrap(), &|| {
        let _ = fs::remove_file(&last);
    }];
    for change in changes {
        fs::write(&last, "short").unwrap();
        let result =
            worlds.backup_with_cancel("w", &forced, &CancellationToken::new(), |_| change());
        assert!(matches!(result, Err(WorldError::Changed(_))), "{result:?}");
    }
    assert!(worlds.backups("w").unwrap().is_empty());
}

#[cfg(windows)]
#[test]
fn a_restore_waits_for_whoever_reads_the_world() {
    let tmp = TempDir::new("w_read");
    world(&tmp, "w");
    let worlds = Worlds::at(tmp.path());
    worlds.backup("w", &manual()).unwrap();
    let open = File::open(tmp.join("saves/w/level.dat")).unwrap();
    let reader = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        drop(open);
    });
    worlds.restore("w", &replace()).unwrap();
    reader.join().unwrap();
}
