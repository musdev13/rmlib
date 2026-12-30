#![cfg(all(
    feature = "instances",
    feature = "modrinth",
    feature = "fabric",
    feature = "resman-mods",
    feature = "resman-worlds"
))]

mod common;
#[path = "common/http.rs"]
mod http;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::{HomeGuard, TempDir, write_file};
use rmlib::extra::instances::{
    InstanceError, Instances, KeptReason, PackError, PackEvent, PackPlan, PackRepairOptions,
    PackReport, PackUpdateOptions, ReplacedReason, download_pack_version, find_pack_version,
};
use rmlib::extra::modrinth::{VersionType, hash};
use rmlib::extra::resman::mods::{create_lock, load_lock, save_lock};
use rmlib::extra::resman::worlds::{BackupReason, Worlds};
use serde_json::{Value, json};

/// A pack in the making. The content of a downloaded file is its name in the address.
struct Pack {
    version: &'static str,
    minecraft: &'static str,
    files: Vec<Value>,
    inside: Vec<(&'static str, &'static str)>,
    base: String,
}

impl Pack {
    fn file(mut self, path: &str, project: &str, content: &str) -> Self {
        self.files.push(json!({
            "path": path,
            "downloads": [
                format!("{}/{content}", self.base),
                format!("https://cdn.modrinth.com/data/{project}/versions/x/{content}"),
            ],
            "hashes": {"sha1": hash::sha1_bytes(content.as_bytes())},
            "fileSize": content.len(),
        }));
        self
    }

    fn optional(mut self) -> Self {
        self.files.last_mut().unwrap()["env"] = json!({"client": "optional"});
        self
    }

    fn inside(mut self, path: &'static str, content: &'static str) -> Self {
        self.inside.push((path, content));
        self
    }
}

struct Fixture {
    instances: Instances,
    dir: PathBuf,
    /// SHA-1 of mods that Modrinth knows, with their projects.
    known: Arc<Mutex<BTreeMap<String, String>>>,
    /// What the server has at an address, over the rest.
    answers: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    server: http::Server,
    tmp: TempDir,
    // Holds the environment lock, which also covers the API variable
    _home: HomeGuard,
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    runtime.unwrap().block_on(future)
}

fn fixture(name: &str) -> Fixture {
    let tmp = TempDir::new(name);
    let home = HomeGuard::new(tmp.path());
    let known: Arc<Mutex<BTreeMap<String, String>>> = Arc::default();
    let projects = Arc::clone(&known);
    let answers: Arc<Mutex<BTreeMap<String, Vec<u8>>>> = Arc::default();
    let set = Arc::clone(&answers);
    let server = http::Server::route(move |_, path, stream| {
        let set = set
            .lock()
            .unwrap()
            .get(path.split('?').next().unwrap())
            .cloned();
        if let Some(answer) = set {
            http::ok(stream, &answer);
        } else if path == "/version_files" {
            let found: serde_json::Map<String, Value> = projects
                .lock()
                .unwrap()
                .iter()
                .map(|(sha1, project)| (sha1.clone(), json!({"id": "v", "project_id": project})))
                .collect();
            http::ok(stream, Value::Object(found).to_string().as_bytes());
        } else if path.contains("missing") {
            http::status(stream, 404);
        } else {
            http::ok(stream, path.trim_start_matches('/').as_bytes());
        }
    });
    // SAFETY: every test holds the environment lock of `HomeGuard`
    unsafe { std::env::set_var("RML_MODRINTH_API", server.url("")) };
    let instances = Instances::at(tmp.join("instances"));
    Fixture {
        dir: tmp.join("instances/fun"),
        instances,
        known,
        answers,
        server,
        tmp,
        _home: home,
    }
}

impl Fixture {
    fn pack(&self, version: &'static str) -> Pack {
        Pack {
            version,
            minecraft: "1.21.1",
            files: Vec::new(),
            inside: Vec::new(),
            base: self.server.url(""),
        }
    }

    fn first(&self) -> Pack {
        self.pack("1")
            .file("mods/a-1.jar", "A", "a-1")
            .file("mods/b-1.jar", "B", "b-1")
            .file("mods/gone.jar", "G", "gone")
            .file("mods/extra-1.jar", "E", "extra-1")
            .optional()
            .file("resourcepacks/r-1.zip", "R", "r-1")
            .inside("config/same.toml", "same")
            .inside("config/set.toml", "set-1")
            .inside("config/old.toml", "old")
            .inside("kubejs/main.js", "main-1")
            .inside("book/page.json", "page-1")
    }

    fn second(&self) -> Pack {
        self.pack("2")
            .file("mods/a-2.jar", "A", "a-2")
            .file("mods/b-2.jar", "B", "b-2")
            .file("mods/extra-2.jar", "E", "extra-2")
            .optional()
            .file("mods/new.jar", "N", "new")
            .file("resourcepacks/r-2.zip", "R", "r-2")
            .inside("config/same.toml", "same")
            .inside("config/set.toml", "set-2")
            .inside("kubejs/main.js", "main-2")
            .inside("book/page.json", "page-2")
            .inside("book/more.json", "more")
    }

    fn write(&self, pack: Pack) -> PathBuf {
        let path = self.tmp.join(&format!("{}.mrpack", pack.version));
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("modrinth.index.json", options).unwrap();
        let manifest = json!({
            "name": "Fun", "versionId": pack.version, "files": pack.files,
            "dependencies": {"minecraft": pack.minecraft, "fabric-loader": "0.16.0"},
        });
        zip.write_all(manifest.to_string().as_bytes()).unwrap();
        for (name, content) in pack.inside {
            zip.start_file(format!("overrides/{name}"), options)
                .unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    fn import(&self, pack: Pack, skip: &[&str]) -> PathBuf {
        let archive = self.write(pack);
        let skip: Vec<String> = skip.iter().map(|s| s.to_string()).collect();
        let import = self
            .instances
            .import_mrpack_without(&archive, Some("fun"), &skip, |_, _| {});
        block_on(import).unwrap();
        archive
    }

    fn plan(&self, pack: Pack, options: &PackUpdateOptions) -> Result<PackPlan, PackError> {
        let archive = self.write(pack);
        block_on(self.instances.plan_pack_update("fun", &archive, options))
    }

    fn apply(&self, plan: &PackPlan) -> Result<PackReport, PackError> {
        block_on(self.instances.apply_pack(plan, |_| {}))
    }

    fn repair(&self, archive: Option<&Path>, files: &[&str]) -> Result<PackPlan, PackError> {
        let mut options = PackRepairOptions::default();
        options.archive = archive.map(Path::to_path_buf);
        options.files = files.iter().map(|f| f.to_string()).collect();
        block_on(self.instances.plan_pack_repair("fun", &options))
    }

    fn files(&self) -> BTreeMap<String, String> {
        fn walk(dir: &Path, name: &str, out: &mut BTreeMap<String, String>) {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{name}{}", entry.file_name().to_string_lossy());
                if name.starts_with(".rml") || name.starts_with("rml") || name == "saves" {
                    continue;
                }
                if entry.path().is_dir() {
                    walk(&entry.path(), &format!("{name}/"), out);
                } else {
                    out.insert(name, fs::read_to_string(entry.path()).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.dir, "", &mut out);
        out
    }

    fn set(&self, path: &str, content: &str) {
        write_file(&self.dir.join(path), content.as_bytes());
    }

    fn remove(&self, path: &str) {
        fs::remove_file(self.dir.join(path)).unwrap();
    }

    fn disable(&self, path: &str) {
        let from = self.dir.join(path);
        fs::rename(&from, self.dir.join(format!("{path}.disabled"))).unwrap();
    }

    fn snapshots(&self) -> usize {
        let snapshots = self.instances.snapshots("fun").unwrap();
        snapshots.list().unwrap().len()
    }
}

fn expected(files: &[(&str, &str)]) -> BTreeMap<String, String> {
    let pair = |(a, b): &(&str, &str)| (a.to_string(), b.to_string());
    files.iter().map(pair).collect()
}

fn kept(plan: &PackPlan) -> Vec<(&str, KeptReason)> {
    plan.kept
        .iter()
        .map(|k| (k.path.as_str(), k.reason))
        .collect()
}

fn replaced(plan: &PackPlan) -> Vec<(&str, ReplacedReason)> {
    let mut all: Vec<_> = plan
        .replaced
        .iter()
        .map(|file| (file.path.as_str(), file.reason))
        .collect();
    all.sort_by_key(|(path, _)| *path);
    all
}

fn defaults() -> PackUpdateOptions {
    PackUpdateOptions::default()
}

#[test]
fn an_untouched_instance_follows_the_pack_and_can_be_rolled_back() {
    let f = fixture("pack_plain");
    f.import(f.first(), &[]);
    f.set("options.txt", "resourcePacks:[\"file/r-1.zip\"]");
    f.set("mods/mine.jar", "mine");
    f.disable("mods/b-1.jar");
    let before = f.files();
    let lock = f.dir.join("mods/rml-mods.lock.json");
    save_lock(&lock, &create_lock(&f.dir.join("mods")).unwrap()).unwrap();

    let mut second = f.second();
    second.minecraft = "1.21.4";
    let plan = f.plan(second, &defaults()).unwrap();
    assert_eq!(f.files().len(), before.len() + 1);
    assert_eq!((&*plan.from.version, &*plan.to.version), ("1", "2"));
    let minecraft = plan.minecraft.as_ref().unwrap();
    assert_eq!((&*minecraft.from, &*minecraft.to), ("1.21.1", "1.21.4"));
    assert_eq!(plan.loader, None);
    assert_eq!(plan.added, ["book/more.json", "mods/new.jar"]);
    assert_eq!(plan.removed, ["config/old.toml", "mods/gone.jar"]);
    assert!(plan.kept.is_empty(), "{:?}", plan.kept);
    let disabled = plan.updated.iter().find(|u| u.file.contains("b-1"));
    assert_eq!(disabled.unwrap().new_file, "mods/b-2.jar.disabled");

    let report = f.apply(&plan).unwrap();
    assert_eq!((report.added, report.updated, report.removed), (2, 7, 2));
    let mut files = f.files();
    let locked: Vec<String> = load_lock(&lock)
        .unwrap()
        .entries
        .into_iter()
        .map(|e| e.filename)
        .collect();
    assert_eq!(
        locked,
        [
            "a-2.jar",
            "b-2.jar.disabled",
            "extra-2.jar",
            "mine.jar",
            "new.jar"
        ]
    );
    files.remove("mods/rml-mods.lock.json");
    assert_eq!(
        files,
        expected(&[
            ("book/more.json", "more"),
            ("book/page.json", "page-2"),
            ("config/same.toml", "same"),
            ("config/set.toml", "set-2"),
            ("kubejs/main.js", "main-2"),
            ("mods/a-2.jar", "a-2"),
            ("mods/b-2.jar.disabled", "b-2"),
            ("mods/extra-2.jar", "extra-2"),
            ("mods/mine.jar", "mine"),
            ("mods/new.jar", "new"),
            ("options.txt", "resourcePacks:[\"file/r-2.zip\"]"),
            ("resourcepacks/r-2.zip", "r-2"),
        ])
    );
    let instance = f.instances.get("fun").unwrap();
    assert_eq!(instance.config.version_id.as_deref(), Some("1.21.4"));
    assert_eq!(instance.pack.unwrap().version, "2");
    let again = f.plan(f.second(), &defaults()).unwrap();
    assert!(again.added.is_empty() && again.updated.is_empty() && again.removed.is_empty());

    let snapshots = f.instances.snapshots("fun").unwrap();
    snapshots
        .rollback(report.snapshot.unwrap(), |_| {})
        .unwrap();
    let mut files = f.files();
    files.remove("mods/rml-mods.lock.json");
    assert_eq!(files, before);
    let instance = f.instances.get("fun").unwrap();
    assert_eq!(instance.config.version_id.as_deref(), Some("1.21.1"));
    assert_eq!(
        f.plan(f.second(), &defaults()).unwrap().added,
        ["book/more.json", "mods/new.jar"]
    );
}

#[test]
fn what_the_player_changed_stays_unless_asked_for() {
    let f = fixture("pack_changed");
    f.import(f.first(), &[]);
    f.set("config/set.toml", "my setting");
    f.set("config/old.toml", "my old setting");
    f.set("config/same.toml", "my other setting");
    f.set("book/more.json", "my own book");
    f.remove("mods/a-1.jar");
    f.set("mods/b-1.jar", "damaged");

    let plan = f.plan(f.second(), &defaults()).unwrap();
    let all = [
        ("book/more.json", KeptReason::Occupied),
        ("config/set.toml", KeptReason::Changed),
        ("mods/a-2.jar", KeptReason::Deleted),
        ("config/old.toml", KeptReason::Dropped),
    ];
    assert_eq!(kept(&plan), all);

    let mut options = defaults();
    options.take = ["config/set.toml", "book/more.json", "mods/a-2.jar"]
        .map(String::from)
        .into();
    let taking = f.plan(f.second(), &options).unwrap();
    assert_eq!(kept(&taking), all[3..]);
    // What is taken or put back over a change is named
    use ReplacedReason::Changed;
    assert_eq!(replaced(&plan), [("mods/b-1.jar", Changed)]);
    assert_eq!(
        replaced(&taking),
        [
            ("book/more.json", Changed),
            ("config/set.toml", Changed),
            ("mods/b-1.jar", Changed)
        ]
    );
    options.take = vec!["config/none.toml".into()];
    let error = f.plan(f.second(), &options).unwrap_err();
    assert!(matches!(error, PackError::NoSuchFile(_)), "{error}");

    f.apply(&plan).unwrap();
    let files = f.files();
    assert_eq!(files["config/set.toml"], "my setting");
    assert_eq!(files["config/old.toml"], "my old setting");
    assert_eq!(files["config/same.toml"], "my other setting");
    assert_eq!(files["book/more.json"], "my own book");
    assert_eq!(files["mods/b-2.jar"], "b-2");
    assert!(!files.contains_key("mods/a-2.jar"));
    let snapshot = f.instances.snapshots("fun").unwrap();
    snapshot.rollback(1, |_| {}).unwrap();

    options.take = ["config/set.toml", "book/more.json", "mods/a-2.jar"]
        .map(String::from)
        .into();
    f.apply(&f.plan(f.second(), &options).unwrap()).unwrap();
    let files = f.files();
    assert_eq!(files["config/set.toml"], "set-2");
    assert_eq!(files["book/more.json"], "more");
    assert_eq!(files["mods/a-2.jar"], "a-2");
}

#[test]
fn a_mod_installed_by_hand_gives_way_to_that_of_the_pack() {
    let f = fixture("pack_own");
    let same = |pack: Pack| pack.file("mods/same-1.jar", "S", "same-1");
    f.import(same(f.first()), &[]);
    // The new pack changes `a` but not `same`, and `new` is only in the new one
    f.remove("mods/a-1.jar");
    f.set("mods/a-9.jar", "a-9");
    f.remove("mods/same-1.jar");
    f.set("mods/same-9.jar", "same-9");
    f.set("mods/new-0.jar.disabled", "new-0");
    f.set("mods/mine.jar", "mine");
    for (content, project) in [("a-9", "A"), ("same-9", "S"), ("new-0", "N"), ("mine", "M")] {
        let sha1 = hash::sha1_bytes(content.as_bytes());
        f.known.lock().unwrap().insert(sha1, project.into());
    }

    assert!(f.repair(None, &[]).unwrap().is_empty());

    let plan = f.plan(same(f.second()), &defaults()).unwrap();
    assert!(plan.kept.is_empty(), "{:?}", plan.kept);
    let other = ReplacedReason::OtherVersion;
    assert_eq!(
        replaced(&plan),
        [
            ("mods/a-9.jar", other),
            ("mods/new-0.jar.disabled", other),
            ("mods/same-9.jar", other)
        ]
    );
    f.apply(&plan).unwrap();
    let files = f.files();
    let mods: Vec<&str> = files
        .keys()
        .filter_map(|name| name.strip_prefix("mods/"))
        .collect();
    assert_eq!(
        mods,
        [
            "a-2.jar",
            "b-2.jar",
            "extra-2.jar",
            "mine.jar",
            "new.jar.disabled",
            "same-1.jar"
        ]
    );
}

#[test]
fn a_mod_is_known_by_its_content_and_can_be_switched_on() {
    let f = fixture("pack_names");
    let off = |pack: Pack, n: &'static str| {
        let content = format!("off-{n}");
        pack.file(&format!("mods/{content}.jar.disabled"), "O", &content)
    };
    f.import(off(f.first(), "1"), &[]);
    // Upgraded by hand to what the next pack has under another name
    f.remove("mods/a-1.jar");
    f.set("mods/a+2.jar", "a-2");
    let from = f.dir.join("mods/off-1.jar.disabled");
    fs::rename(from, f.dir.join("mods/off-1.jar")).unwrap();
    let sha1 = hash::sha1_bytes(b"a-2");
    f.known.lock().unwrap().insert(sha1, "A".into());
    assert!(f.repair(None, &[]).unwrap().is_empty());
    f.known.lock().unwrap().clear();

    let plan = f.plan(off(f.second(), "2"), &defaults()).unwrap();
    assert!(plan.kept.is_empty(), "{:?}", plan.kept);
    f.apply(&plan).unwrap();
    let files = f.files();
    assert_eq!(files["mods/a-2.jar"], "a-2");
    assert_eq!(files["mods/off-2.jar"], "off-2");
    for gone in ["mods/a+2.jar", "mods/off-1.jar", "mods/off-2.jar.disabled"] {
        assert!(!files.contains_key(gone), "{gone}");
    }
}

#[test]
fn files_left_out_stay_out() {
    let f = fixture("pack_skip");
    f.import(f.first(), &["mods/extra-1.jar"]);
    assert!(!f.files().contains_key("mods/extra-1.jar"));
    assert!(f.repair(None, &[]).unwrap().is_empty());

    let plan = f.plan(f.second(), &defaults()).unwrap();
    assert_eq!(plan.added, ["book/more.json", "mods/new.jar"]);
    assert!(plan.kept.is_empty(), "{:?}", plan.kept);

    let mut options = defaults();
    options.skip = Some(Vec::new());
    let plan = f.plan(f.second(), &options).unwrap();
    assert!(plan.added.contains(&"mods/extra-2.jar".to_string()));
    f.apply(&plan).unwrap();

    options.skip = Some(vec!["mods/extra-2.jar".into()]);
    let plan = f.plan(f.second(), &options).unwrap();
    assert_eq!(plan.removed, ["mods/extra-2.jar"]);
    options.skip = Some(vec!["mods/a-2.jar".into()]);
    let error = f.plan(f.second(), &options).unwrap_err();
    assert!(error.to_string().contains("not optional"), "{error}");
}

#[test]
fn a_repair_brings_back_what_is_missing_and_what_is_asked_for() {
    let f = fixture("pack_repair");
    let archive = f.import(f.first(), &[]);
    let original = f.files();
    assert!(f.repair(None, &[]).unwrap().is_empty());

    f.disable("mods/a-1.jar");
    f.remove("mods/gone.jar");
    f.remove("kubejs/main.js");
    f.set("mods/b-1.jar", "damaged");
    f.set("config/set.toml", "my setting");
    let plan = f.repair(None, &[]).unwrap();
    assert_eq!(plan.added, ["mods/gone.jar"]);
    assert_eq!(
        kept(&plan),
        [
            ("mods/b-1.jar", KeptReason::Differs),
            ("kubejs/main.js", KeptReason::NeedsArchive),
        ]
    );
    f.apply(&plan).unwrap();
    assert_eq!(f.files()["mods/gone.jar"], "gone");
    assert_eq!(f.files()["mods/b-1.jar"], "damaged");

    let error = f.repair(None, &["kubejs/main.js"]).unwrap_err();
    assert!(matches!(error, PackError::NeedsArchive(_)), "{error}");
    let error = f.repair(None, &["mods/none.jar"]).unwrap_err();
    assert!(matches!(error, PackError::NoSuchFile(_)), "{error}");
    let other = f.write(f.second());
    let error = f.repair(Some(&other), &[]).unwrap_err();
    assert!(matches!(error, PackError::WrongArchive(_)), "{error}");

    let plan = f.repair(Some(&archive), &[]).unwrap();
    assert_eq!(plan.added, ["kubejs/main.js"]);
    assert_eq!(kept(&plan), [("mods/b-1.jar", KeptReason::Differs)]);
    let asked = ["kubejs/main.js", "mods/b-1.jar", "config/set.toml"];
    let plan = f.repair(Some(&archive), &asked).unwrap();
    let report = f.apply(&plan).unwrap();
    assert_eq!((report.added, report.updated), (1, 2));
    assert!(report.worlds.is_empty());
    let files = f.files();
    assert_eq!(files["mods/a-1.jar.disabled"], "a-1");
    fs::rename(
        f.dir.join("mods/a-1.jar.disabled"),
        f.dir.join("mods/a-1.jar"),
    )
    .unwrap();
    assert_eq!(f.files(), original);
}

#[test]
fn a_failure_leaves_the_instance_as_it_was() {
    let f = fixture("pack_fail");
    f.import(f.first(), &[]);
    // A file of the player where the pack wants a directory
    f.set("shelf", "mine");
    let before = f.files();
    let unchanged = || {
        assert_eq!(f.files(), before);
        let snapshots = f.instances.snapshots("fun").unwrap();
        assert!(!snapshots.pending());
        let pack = f.instances.get("fun").unwrap().pack.unwrap();
        assert_eq!(pack.version, "1");
    };

    let plan = f
        .plan(f.second().inside("shelf/book.json", "x"), &defaults())
        .unwrap();
    let error = f.apply(&plan).unwrap_err();
    assert!(matches!(error, PackError::RolledBack(_)), "{error}");
    unchanged();
    assert!(!f.repair(None, &[]).unwrap().to.version.is_empty());

    let lost = f.second().file("mods/z.jar", "Z", "missing");
    let mut lost = lost;
    let urls = &mut lost.files.last_mut().unwrap()["downloads"];
    *urls = json!([urls[0]]);
    let plan = f.plan(lost, &defaults()).unwrap();
    let error = f.apply(&plan).unwrap_err();
    assert!(matches!(error, PackError::Modrinth(_)), "{error}");
    unchanged();

    let mut huge = f.second();
    huge.files[0]["fileSize"] = json!(1u64 << 60);
    let plan = f.plan(huge, &defaults()).unwrap();
    let hits = f.server.hits();
    match f.apply(&plan).unwrap_err() {
        PackError::Io { source, .. } => {
            assert_eq!(source.kind(), std::io::ErrorKind::StorageFull);
        }
        error => panic!("{error}"),
    }
    assert_eq!(f.server.hits(), hits);
    unchanged();

    let plan = f.plan(f.second(), &defaults()).unwrap();
    f.set("config/set.toml", "changed meanwhile");
    let error = f.apply(&plan).unwrap_err();
    assert!(matches!(error, PackError::Changed(_)), "{error}");
}

/// Locks `session.lock` as Java does.
#[cfg(target_os = "linux")]
fn lock_world(file: &fs::File) {
    use std::os::fd::AsRawFd;
    // An OFD lock also conflicts within this process
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = libc::F_WRLCK as _;
    let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_OFD_SETLK, &lock) };
    assert_eq!(result, 0);
}

#[cfg(windows)]
fn lock_world(file: &fs::File) {
    file.lock().unwrap();
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn a_world_open_in_a_game_stops_the_update() {
    use rmlib::extra::resman::worlds::WorldError;
    let f = fixture("pack_open_world");
    f.import(f.first(), &[]);
    f.set("saves/w/level.dat", "level");
    f.set("saves/w/session.lock", "x");
    let game = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(f.dir.join("saves/w/session.lock"))
        .unwrap();
    lock_world(&game);

    let plan = f.plan(f.second(), &defaults()).unwrap();
    let before = f.files();
    let error = f.apply(&plan).unwrap_err();
    assert!(
        matches!(error, PackError::World(WorldError::InUse(_))),
        "{error}"
    );
    assert_eq!((f.files(), f.snapshots()), (before, 0));
    assert!(Worlds::at(&f.dir).backups("w").unwrap().is_empty());

    drop(game);
    f.apply(&plan).unwrap();
}

#[test]
fn worlds_are_backed_up_first() {
    let f = fixture("pack_worlds");
    f.import(f.first(), &[]);
    f.set("saves/w/level.dat", "level");
    let worlds = Worlds::at(&f.dir);
    let count = || worlds.backups("w").unwrap().len();
    let plan = f.plan(f.second(), &defaults()).unwrap();

    let events = Mutex::new(Vec::new());
    let apply = f.instances.apply_pack(&plan, |event| {
        let text = match event {
            PackEvent::BackingUpWorld(world) => format!("world {world}"),
            PackEvent::WorldBackup(progress) if progress.done == progress.total => "done".into(),
            PackEvent::Installing(_) => "installing".into(),
            _ => return,
        };
        let mut events = events.lock().unwrap();
        if events.last() != Some(&text) {
            events.push(text);
        }
    });
    let report = block_on(apply).unwrap();
    assert_eq!(*events.lock().unwrap(), ["world w", "done", "installing"]);
    assert_eq!(report.worlds[0].reason, BackupReason::Update);

    let versions = [f.first(), f.second(), f.first(), f.second()];
    for (n, pack) in versions.into_iter().enumerate() {
        let plan = f.plan(pack, &defaults()).unwrap();
        assert_eq!(f.apply(&plan).unwrap().worlds.len(), usize::from(n > 0));
        f.set("saves/w/level.dat", &format!("level {n}"));
    }
    assert_eq!(count(), 2);

    let mut options = defaults();
    options.backup_worlds = false;
    let plan = f.plan(f.first(), &options).unwrap();
    assert!(f.apply(&plan).unwrap().worlds.is_empty());
}

#[test]
fn an_instance_that_cannot_be_updated_is_refused() {
    let f = fixture("pack_refused");
    f.import(f.first(), &[]);
    let plan = f.plan(f.second(), &defaults()).unwrap();
    let sessions = f.dir.join("rml-playtime/sessions");
    write_file(&sessions.join("1.json"), b"{}");
    let lock = fs::File::create(sessions.join("1.lock")).unwrap();
    lock.lock().unwrap();
    let error = f.apply(&plan).unwrap_err();
    assert!(matches!(error, PackError::Running(_)), "{error}");
    drop(lock);

    f.remove("rml-pack.json");
    let error = f.plan(f.second(), &defaults()).unwrap_err();
    assert!(matches!(error, PackError::NoRecord(_)), "{error}");
    f.set(
        "rml-pack.json",
        r#"{"schema":3,"sha1":"","dependencies":{},"files":[],"overrides":{}}"#,
    );
    let error = f.repair(None, &[]).unwrap_err();
    assert!(error.to_string().contains("newer"), "{error}");
    f.set(
        "rml-pack.json",
        r#"{"schema":1,"sha1":"","dependencies":{},"files":[],"overrides":{"../x":""}}"#,
    );
    let error = f.repair(None, &[]).unwrap_err();
    assert!(error.to_string().contains("unsafe path"), "{error}");
    let error = block_on(f.instances.plan_pack_repair("none", &Default::default()));
    assert!(matches!(
        error,
        Err(PackError::Instance(InstanceError::NotFound(_)))
    ));
}

#[test]
fn a_pack_does_not_reach_worlds_accounts_and_launcher_files() {
    let f = fixture("pack_private");
    f.import(f.first().inside("saves/map/level.dat", "map"), &[]);
    // A map of the pack is installed once and belongs to the player from then on
    assert!(f.dir.join("saves/map/level.dat").is_file());
    f.set("saves/map/level.dat", "played");
    let config = fs::read(f.dir.join("rml.json")).unwrap();
    let hostile = f
        .second()
        .inside("saves/map/level.dat", "map-2")
        .inside("RML.json", "{\"java\":\"/bin/evil\"}")
        .inside("rml-pack.json", "{}")
        .inside(".rml/snapshots/journal.json", "{}")
        .inside("ms/account.json", "{}");
    let plan = f.plan(hostile, &defaults()).unwrap();
    assert_eq!(plan.added, ["book/more.json", "mods/new.jar"]);
    assert!(plan.kept.is_empty(), "{:?}", plan.kept);
    f.apply(&plan).unwrap();
    let read = |path: &str| fs::read_to_string(f.dir.join(path)).unwrap();
    assert_eq!(read("saves/map/level.dat"), "played");
    let changed = read("rml.json").replace("\"2\"", "\"1\"");
    assert_eq!(changed.as_bytes(), config);
    assert!(!f.dir.join("ms").exists());
}

/// Names in lower case: a file system that ignores it can keep the old one.
fn lower(files: BTreeMap<String, String>) -> BTreeMap<String, String> {
    files
        .into_iter()
        .map(|(name, content)| (name.to_lowercase(), content))
        .collect()
}

#[test]
fn a_file_taken_over_from_the_player_comes_back() {
    let f = fixture("pack_taken");
    f.import(f.first(), &[]);
    // Neither in the old pack nor in a directory that snapshots always hold
    f.set("servers.dat", "mine");
    let before = f.files();
    let mut options = defaults();
    options.take = vec!["servers.dat".into()];
    let second = || f.second().inside("servers.dat", "pack");

    let plan = f.plan(second(), &options).unwrap();
    let id = f.apply(&plan).unwrap().snapshot.unwrap();
    assert_eq!(f.files()["servers.dat"], "pack");
    let snapshots = f.instances.snapshots("fun").unwrap();
    snapshots.rollback(id, |_| {}).unwrap();
    assert_eq!(f.files(), before);

    f.set("shelf", "mine");
    let before = f.files();
    let plan = f
        .plan(second().inside("shelf/book.json", "x"), &options)
        .unwrap();
    let error = f.apply(&plan).unwrap_err();
    assert!(matches!(error, PackError::RolledBack(_)), "{error}");
    assert_eq!(f.files(), before);
}

#[test]
fn a_rollback_saves_the_files_that_the_pack_has_dropped() {
    let f = fixture("pack_dropped");
    f.import(f.first(), &[]);
    f.set("book/page.json", "mine");
    let mut second = f.second();
    second.inside.retain(|(path, _)| *path != "book/page.json");
    let plan = f.plan(second, &defaults()).unwrap();
    assert_eq!(kept(&plan), [("book/page.json", KeptReason::Dropped)]);
    let id = f.apply(&plan).unwrap().snapshot.unwrap();
    f.set("book/page.json", "mine, later");
    let snapshots = f.instances.snapshots("fun").unwrap();
    let back = snapshots.rollback(id, |_| {}).unwrap();
    assert_eq!(f.files()["book/page.json"], "mine");
    snapshots.rollback(back.previous.unwrap(), |_| {}).unwrap();
    assert_eq!(f.files()["book/page.json"], "mine, later");
}

#[test]
fn a_name_that_changes_only_its_case_is_the_same_file() {
    let f = fixture("pack_case");
    let first = f
        .first()
        .file("mods/Case-Same.jar", "C", "case-same")
        .file("mods/Case.jar", "D", "case-1")
        .inside("config/Same-Case.toml", "case")
        .inside("config/New-Case.toml", "case-1");
    f.import(first, &[]);
    let second = f
        .second()
        .file("mods/case-same.jar", "C", "case-same")
        .file("mods/case.jar", "D", "case-2")
        .inside("config/same-case.toml", "case")
        .inside("config/new-case.toml", "case-2");
    let plan = f.plan(second, &defaults()).unwrap();
    assert!(plan.kept.is_empty(), "{:?}", plan.kept);
    f.apply(&plan).unwrap();
    let files = lower(f.files());
    for (path, content) in [
        ("mods/case-same.jar", "case-same"),
        ("mods/case.jar", "case-2"),
        ("config/same-case.toml", "case"),
        ("config/new-case.toml", "case-2"),
    ] {
        assert_eq!(files.get(path).map(String::as_str), Some(content), "{path}");
    }
}

#[test]
fn a_mod_inside_the_pack_can_be_switched_by_it() {
    let f = fixture("pack_switch");
    let first = f
        .first()
        .inside("mods/on.jar.disabled", "on")
        .inside("mods/on-new.jar.disabled", "on-1")
        .inside("mods/off.jar", "off")
        .inside("mods/off-new.jar", "off-1");
    f.import(first, &[]);
    let second = f
        .second()
        .inside("mods/on.jar", "on")
        .inside("mods/on-new.jar", "on-2")
        .inside("mods/off.jar.disabled", "off")
        .inside("mods/off-new.jar.disabled", "off-2");
    let plan = f.plan(second, &defaults()).unwrap();
    assert!(plan.kept.is_empty(), "{:?}", plan.kept);
    f.apply(&plan).unwrap();
    let files = f.files();
    let mods: Vec<(&str, &str)> = files
        .iter()
        .filter(|(name, _)| name.starts_with("mods/on") || name.starts_with("mods/off"))
        .map(|(name, content)| (name.as_str(), content.as_str()))
        .collect();
    assert_eq!(
        mods,
        [
            ("mods/off-new.jar.disabled", "off-2"),
            ("mods/off.jar.disabled", "off"),
            ("mods/on-new.jar", "on-2"),
            ("mods/on.jar", "on"),
        ]
    );
}

#[test]
fn settings_saved_during_the_download_are_not_lost() {
    let f = fixture("pack_settings");
    f.import(f.first(), &[]);
    let plan = f.plan(f.second(), &defaults()).unwrap();
    let apply = f.instances.apply_pack(&plan, |event| {
        if matches!(event, PackEvent::Downloading { done: 1, .. }) {
            let mut instance = f.instances.get("fun").unwrap();
            instance.config.game_args = Some("--demo".into());
            f.instances.save(&instance).unwrap();
        }
    });
    block_on(apply).unwrap();
    let instance = f.instances.get("fun").unwrap();
    assert_eq!(instance.config.game_args.as_deref(), Some("--demo"));
    assert_eq!(instance.pack.unwrap().version, "2");
}

#[test]
fn the_version_that_is_installed_is_no_change() {
    let f = fixture("pack_again");
    let archive = f.import(f.first(), &[]);
    f.set("config/set.toml", "my setting");
    let options = defaults();
    let plan = block_on(f.instances.plan_pack_update("fun", &archive, &options)).unwrap();
    assert!(plan.is_empty());
    assert_eq!(f.apply(&plan).unwrap().snapshot, None);
}

#[test]
fn a_failure_leaves_a_file_of_the_player_that_the_new_pack_has_too() {
    let f = fixture("pack_same_name");
    f.import(f.first(), &[]);
    f.set("servers.dat", "mine");
    f.set("shelf", "mine");
    let before = f.files();
    let second = || f.second().inside("servers.dat", "pack");
    let plan = f
        .plan(second().inside("shelf/book.json", "x"), &defaults())
        .unwrap();
    assert_eq!(kept(&plan), [("servers.dat", KeptReason::Occupied)]);
    let error = f.apply(&plan).unwrap_err();
    assert!(matches!(error, PackError::RolledBack(_)), "{error}");
    assert_eq!(f.files(), before);

    // Back to a snapshot from before the file was known: it stays, those of the pack go
    let snapshots = f.instances.snapshots("fun").unwrap();
    let id = snapshots.create(None, |_| {}).unwrap().id;
    f.apply(&f.plan(second(), &defaults()).unwrap()).unwrap();
    assert!(f.files().contains_key("book/more.json"));
    snapshots.rollback(id, |_| {}).unwrap();
    assert_eq!(f.files(), before);
}

#[test]
fn the_options_of_a_shader_can_be_in_the_pack() {
    let f = fixture("pack_shader");
    let shader = |pack: Pack, n: &str| {
        let content = format!("s-{n}");
        pack.file(&format!("shaderpacks/{content}.zip"), "S", &content)
    };
    let first = shader(f.first(), "1").inside("shaderpacks/s-1.zip.txt", "options-1");
    let second = || shader(f.second(), "2").inside("shaderpacks/s-2.zip.txt", "options-2");
    f.import(first, &[]);
    f.set("config/iris.properties", "shaderPack=s-1.zip\n");
    let plan = f.plan(second(), &defaults()).unwrap();
    let id = f.apply(&plan).unwrap().snapshot.unwrap();
    let files = f.files();
    assert_eq!(files["config/iris.properties"], "shaderPack=s-2.zip\n");
    assert_eq!(files["shaderpacks/s-2.zip.txt"], "options-2");
    assert!(!files.contains_key("shaderpacks/s-1.zip.txt"));

    let snapshots = f.instances.snapshots("fun").unwrap();
    snapshots.rollback(id, |_| {}).unwrap();
    f.set("shaderpacks/s-1.zip.txt", "mine");
    f.apply(&f.plan(second(), &defaults()).unwrap()).unwrap();
    let files = f.files();
    assert_eq!(files["shaderpacks/s-1.zip.txt"], "mine");
    assert_eq!(files["shaderpacks/s-2.zip.txt"], "options-2");
}

#[test]
fn a_disabled_file_outside_the_usual_directories_follows_the_pack() {
    let f = fixture("pack_elsewhere");
    let global = |pack: Pack, n: &str| {
        let content = format!("g-{n}");
        pack.file(&format!("global_packs/{content}.zip"), "L", &content)
    };
    f.import(global(f.first(), "1"), &[]);
    f.disable("global_packs/g-1.zip");
    let before = f.files();
    let plan = f.plan(global(f.second(), "2"), &defaults()).unwrap();
    let id = f.apply(&plan).unwrap().snapshot.unwrap();
    assert_eq!(f.files()["global_packs/g-2.zip.disabled"], "g-2");
    let snapshots = f.instances.snapshots("fun").unwrap();
    snapshots.rollback(id, |_| {}).unwrap();
    assert_eq!(f.files(), before);
}

#[test]
fn the_pack_and_the_player_switch_mods() {
    let f = fixture("pack_switches");
    let first = f
        .first()
        .file("mods/on-1.jar.disabled", "ON", "on-1")
        .file("mods/off-1.jar", "OFF", "off-1")
        .file("mods/same-1.jar", "S", "same-1")
        .file("mods/both-1.jar", "BOTH", "both-1");
    let second = f
        .second()
        .file("mods/on-2.jar", "ON", "on-2")
        .file("mods/off-2.jar.disabled", "OFF", "off-2")
        .file("mods/same-1.jar", "S", "same-1")
        .file("mods/both-2.jar", "BOTH", "both-2");
    f.import(first, &[]);
    // Other versions installed by hand, with those of the pack switched off for them
    for (name, own, project) in [("same", "same-9", "S"), ("both", "both-9", "BOTH")] {
        f.disable(&format!("mods/{name}-1.jar"));
        f.set(&format!("mods/{own}.jar"), own);
        let sha1 = hash::sha1_bytes(own.as_bytes());
        f.known.lock().unwrap().insert(sha1, project.into());
    }
    f.set("mods/new.jar.disabled", "new-0");
    let sha1 = hash::sha1_bytes(b"new-0");
    f.known.lock().unwrap().insert(sha1, "N".into());

    let plan = f.plan(second, &defaults()).unwrap();
    assert!(plan.kept.is_empty(), "{:?}", plan.kept);
    f.apply(&plan).unwrap();
    let files = f.files();
    let mods: Vec<&str> = files
        .keys()
        .filter_map(|name| name.strip_prefix("mods/"))
        .collect();
    assert_eq!(
        mods,
        [
            "a-2.jar",
            "b-2.jar",
            "both-2.jar",
            "extra-2.jar",
            "new.jar.disabled",
            "off-2.jar.disabled",
            "on-2.jar",
            "same-1.jar"
        ]
    );
    assert_eq!(files["mods/new.jar.disabled"], "new");
}

#[test]
fn a_backup_made_at_a_launch_does_not_count() {
    let f = fixture("pack_launch_backup");
    f.import(f.first(), &[]);
    f.set("saves/w/level.dat", "level");
    let worlds = Worlds::at(&f.dir);
    let mut launch = rmlib::extra::resman::worlds::BackupOptions::default();
    launch.reason = BackupReason::Launch;
    worlds.backup("w", &launch).unwrap();
    let report = f.apply(&f.plan(f.second(), &defaults()).unwrap()).unwrap();
    assert_eq!(report.worlds.len(), 1);
}

#[cfg(unix)]
#[test]
fn a_game_started_during_the_snapshot_stops_the_update() {
    let fixture = fixture("pack_started");
    fixture.import(fixture.first(), &[]);
    let dir = fixture.dir.clone();
    let plan = fixture.plan(fixture.second(), &defaults()).unwrap();
    // A link is reported while the snapshot is taken, after the earlier checks
    std::os::unix::fs::symlink("same.toml", dir.join("config/link")).unwrap();
    let before = fixture.files();
    let session = std::sync::Mutex::new(None);
    let result = block_on(fixture.instances.apply_pack(&plan, |event| {
        if matches!(
            event,
            PackEvent::Snapshot(rmlib::extra::instances::SnapshotEvent::LinkNotFollowed(_))
        ) {
            let sessions = dir.join("rml-playtime/sessions");
            fs::create_dir_all(&sessions).unwrap();
            let file = fs::File::create(sessions.join("a.lock")).unwrap();
            file.lock().unwrap();
            *session.lock().unwrap() = Some(file);
        }
    }));
    assert!(session.lock().unwrap().is_some());
    assert!(matches!(result, Err(PackError::Running(_))));
    assert_eq!(fixture.files(), before);
}

#[cfg(unix)]
#[test]
fn a_linked_folder_is_kept_and_never_written_through() {
    let f = fixture("pack_linked");
    f.import(f.first(), &[]);
    let outside = f.tmp.join("shared");
    for dir in ["config", "resourcepacks"] {
        fs::create_dir_all(&outside).unwrap();
        fs::rename(f.dir.join(dir), outside.join(dir)).unwrap();
        std::os::unix::fs::symlink(outside.join(dir), f.dir.join(dir)).unwrap();
    }
    let read = |name: &str| fs::read_to_string(outside.join(name)).ok();

    let plan = f.plan(f.second(), &defaults()).unwrap();
    let linked: Vec<&str> = plan
        .kept
        .iter()
        .filter(|file| file.reason == KeptReason::Linked)
        .map(|file| file.path.as_str())
        .collect();
    for path in ["config/set.toml", "config/old.toml"] {
        assert!(linked.contains(&path), "{linked:?}");
    }
    assert!(linked.iter().any(|path| path.starts_with("resourcepacks/")));
    // As the pack has it
    assert!(!linked.contains(&"config/same.toml"));
    f.apply(&plan).unwrap();
    assert_eq!(read("config/set.toml").unwrap(), "set-1");
    assert_eq!(read("config/old.toml").unwrap(), "old");
    assert_eq!(read("resourcepacks/r-1.zip").unwrap(), "r-1");
    assert_eq!(
        fs::read_dir(outside.join("resourcepacks")).unwrap().count(),
        1
    );
    // The rest of the pack was updated
    assert_eq!(f.files()["mods/b-2.jar"], "b-2");

    fs::remove_file(outside.join("config/same.toml")).unwrap();
    let repair = f.repair(None, &[]).unwrap();
    assert!(repair.added.is_empty(), "{:?}", repair.added);
    assert!(kept(&repair).contains(&("config/same.toml", KeptReason::Linked)));
    assert!(read("config/same.toml").is_none());
}

#[cfg(windows)]
#[test]
fn a_linked_file_that_cannot_be_read_does_not_stop_a_repair() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = fixture("pack_linked_open");
    f.import(f.first(), &[]);
    let (config, shared) = (f.dir.join("config"), f.tmp.join("shared"));
    fs::rename(&config, &shared).unwrap();
    // Unlike a symbolic link, a junction needs no rights
    let mut link = std::process::Command::new("cmd");
    let plain = |path: &Path| path.to_string_lossy().replace('/', "\\");
    link.args(["/C", "mklink", "/J", &plain(&config), &plain(&shared)]);
    assert!(link.output().unwrap().status.success());
    let mut alone = fs::OpenOptions::new();
    let open = alone
        .read(true)
        .share_mode(0)
        .open(shared.join("same.toml"));
    let plan = f.repair(None, &[]).unwrap();
    assert_eq!(kept(&plan), [("config/same.toml", KeptReason::Linked)]);
    drop(open.unwrap());
}

#[test]
fn a_pack_is_found_on_modrinth_by_its_name() {
    let f = fixture("pack_online");
    let archive = fs::read(f.write(f.first())).unwrap();
    let url = f.server.url("/files/first");
    let version = |number: &str, kind: &str, day: u32, minecraft: &str| {
        json!({
            "id": format!("id-{number}"), "project_id": "P", "version_number": number,
            "version_type": kind, "game_versions": [minecraft], "loaders": ["fabric"],
            "date_published": format!("2024-01-{day:02}T00:00:00Z"),
            "files": [
                {"filename": "signature.zip", "url": "", "hashes": {"sha512": "0"}},
                {"filename": "Fun.mrpack", "primary": true, "url": url, "size": archive.len(),
                 "hashes": {"sha512": hash::sha512_bytes(&archive)}},
            ],
        })
    };
    let set = |path: &str, answer: Value| {
        let mut answers = f.answers.lock().unwrap();
        answers.insert(path.to_string(), answer.to_string().into_bytes());
    };
    let versions = json!([
        version("2", "release", 2, "1.21.1"),
        version("3-beta", "beta", 4, "1.22"),
        version("1", "release", 1, "1.21.1"),
        json!({"id": "x", "version_number": "0", "loaders": ["fabric"]}),
        json!({"id": "y", "version_number": "0", "loaders": ["neoforge"], "game_versions": ["1.21"]}),
    ]);
    set(
        "/project/fun",
        json!({"id": "P", "slug": "fun", "title": "Fun", "project_type": "modpack"}),
    );
    set(
        "/project/sodium",
        json!({"id": "S", "slug": "s", "title": "Sodium", "project_type": "mod"}),
    );
    set("/project/P/version", versions);
    f.answers
        .lock()
        .unwrap()
        .insert("/files/first".into(), archive);

    let find = |project: &str, wanted: Option<&str>, channel| {
        let found = block_on(find_pack_version(project, wanted, channel));
        found.map(|v| v.version_number).map_err(|e| e.to_string())
    };
    let release = VersionType::Release;
    assert_eq!(find("fun", None, release).unwrap(), "2");
    assert_eq!(find("fun", None, VersionType::Beta).unwrap(), "3-beta");
    assert_eq!(find("fun", Some("3-beta"), release).unwrap(), "3-beta");
    assert_eq!(find("fun", Some("id-1"), release).unwrap(), "1");
    let error = |project, wanted| find(project, wanted, release).unwrap_err();
    assert_eq!(error("fun", Some("9")), "Fun has no version 9");
    assert_eq!(find("fun", Some("x"), release).unwrap(), "0");
    let several = error("fun", Some("0"));
    assert!(several.contains("\n  y for neoforge 1.21"), "{several}");
    assert_eq!(error("sodium", None), "Sodium is a mod, not a modpack");
    assert!(error("missing", None).contains("no modpack 'missing'"));
    let hits = f.server.hits();
    for unsafe_name in ["../user", "..", ""] {
        assert!(error(unsafe_name, None).contains("no modpack"));
    }
    assert_eq!(f.server.hits(), hits);

    let mut version = block_on(find_pack_version("fun", None, release)).unwrap();
    let dir = f.tmp.join("downloads");
    fs::create_dir_all(&dir).unwrap();
    let archive = block_on(download_pack_version(&version, &dir)).unwrap();
    block_on(f.instances.import_mrpack(&archive, None, |_, _| {})).unwrap();
    let hits = f.server.hits();
    #[cfg(not(feature = "forge"))]
    {
        version.loaders = vec!["forge".into()];
        let error = block_on(download_pack_version(&version, &dir)).unwrap_err();
        assert_eq!(error.to_string(), "unsupported mod loader: forge");
    }
    assert_eq!(f.server.hits(), hits);
    version.loaders.clear();
    version.files.pop();
    let error = block_on(download_pack_version(&version, &dir)).unwrap_err();
    assert!(matches!(error, PackError::NoPackFile(_)), "{error}");
}

#[test]
fn updates_of_a_pack_are_found_by_its_hash() {
    let f = fixture("pack_updates");
    let sha1 = hash::sha1_file(&f.import(f.first(), &[])).unwrap();
    let made_for = |loader: &str, number: &str, day: u32, minecraft: &str| {
        json!({"id": number, "project_id": "P", "version_number": number,
            "version_type": "release", "loaders": [loader], "game_versions": [minecraft],
            "date_published": format!("2024-01-{day:02}T00:00:00Z")})
    };
    let version = |number: &str, day, minecraft: &str| made_for("fabric", number, day, minecraft);
    let answer = |path: &str, answer: Value| {
        let mut answers = f.answers.lock().unwrap();
        answers.insert(path.to_string(), answer.to_string().into_bytes());
    };
    let set = |path: &str, version: Value| answer(path, json!({&sha1: version}));
    let names = ["fun".to_string(), "none".to_string()];
    let updates = || {
        let one = block_on(f.instances.pack_update("fun", VersionType::Release)).unwrap();
        let all = block_on(f.instances.pack_updates(&names, VersionType::Release)).unwrap();
        assert_eq!(all.keys().collect::<Vec<_>>(), ["fun"]);
        let number =
            |v: Option<&rmlib::extra::modrinth::Version>| v.map(|v| v.version_number.clone());
        let found = (
            number(one.update.as_ref()),
            number(one.later_minecraft.as_ref()),
        );
        assert_eq!(number(all["fun"].update.as_ref()), found.0);
        found
    };

    set("/version_files", version("2", 2, "1.21.1"));
    set("/version_files/update", version("3", 3, "1.21.1"));
    assert_eq!(updates(), (Some("3".into()), None));
    // The answer for the same Minecraft is not told apart by this server
    set("/version_files/update", version("4", 1, "1.22"));
    assert_eq!(updates(), (None, Some("4".into())));

    // Modrinth answers with the newest one for any loader
    let neoforge = || made_for("neoforge", "5", 5, "1.21.1");
    set("/version_files/update", neoforge());
    answer("/project/P/version", json!([neoforge()]));
    assert_eq!(updates(), (None, None));
    let own = [version("2", 2, "1.21.1"), version("3", 3, "1.21.1")];
    answer(
        "/project/P/version",
        json!([neoforge(), version("4", 4, "1.22"), own[0], own[1]]),
    );
    assert_eq!(updates(), (Some("3".into()), Some("4".into())));

    f.answers.lock().unwrap().clear();
    let error = block_on(f.instances.pack_update("fun", VersionType::Release)).unwrap_err();
    assert!(matches!(error, PackError::NotOnModrinth(_)), "{error}");
    let error = block_on(f.instances.pack_update("none", VersionType::Release)).unwrap_err();
    assert!(matches!(error, PackError::Instance(_)), "{error}");
}

#[test]
fn the_project_of_a_pack_is_found_by_its_hash() {
    let f = fixture("pack_project");
    let sha1 = hash::sha1_file(&f.import(f.first(), &[])).unwrap();
    let answer = |path: &str, answer: Value| {
        let mut answers = f.answers.lock().unwrap();
        answers.insert(path.to_string(), answer.to_string().into_bytes());
    };
    let project = || block_on(f.instances.pack_project("fun"));
    let error = project().unwrap_err();
    assert!(matches!(error, PackError::NotOnModrinth(_)), "{error}");
    answer(
        "/version_files",
        json!({&sha1: {"id": "2", "project_id": "P"}}),
    );
    answer(
        "/project/P",
        json!({"id": "P", "slug": "fun-pack", "title": "Fun"}),
    );
    assert_eq!(project().unwrap().slug, "fun-pack");
    let error = block_on(f.instances.pack_project("none")).unwrap_err();
    assert!(matches!(error, PackError::Instance(_)), "{error}");
}
