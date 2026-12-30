#![cfg(all(
    feature = "curseforge",
    feature = "modrinth",
    feature = "instances",
    feature = "fabric",
    feature = "neoforge"
))]

mod common;
#[path = "common/curseforge.rs"]
mod curseforge;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use common::{HomeGuard, TempDir};
use curseforge::{KEY, Site};
use rmlib::extra::curseforge::{CurseForge, CurseForgeError, ReleaseType};
use rmlib::extra::instances::{
    CurseForgeImport, InstanceError, Instances, KeptReason, Loader, PackError, PackPlan,
    PackRepairOptions, PackUpdateOptions, ReplacedReason, Skipped, download_curseforge_pack,
    find_curseforge_pack, is_curseforge_pack,
};
use serde_json::{Value, json};

struct Fixture {
    site: Site,
    client: CurseForge,
    instances: Instances,
    dir: PathBuf,
    downloads: PathBuf,
    tmp: TempDir,
    // Holds the environment lock, which also covers the API variable
    _home: HomeGuard,
}

/// Mods 1 to 3 with two files each, of which only a browser may download those of 2, a
/// resource pack 4 and a world 5. The second files are ten numbers later.
fn fixture(name: &str) -> Fixture {
    let tmp = TempDir::new(name);
    let home = HomeGuard::new(tmp.path());
    let site = Site::start();
    for (id, slug) in [(1, "one"), (2, "two"), (3, "three")] {
        site.project(id, 6, slug);
        for add in [0, 10] {
            let file = 100 + id + add;
            let content = format!("{slug} {file}");
            let name = format!("{slug}-{file}.jar");
            site.file(file, id, &name, content.as_bytes(), "1.21.1 Fabric");
        }
    }
    site.forbid(2);
    site.project(4, 12, "look").project(5, 17, "world");
    site.file(104, 4, "Look.zip", b"look", "1.21.1");
    site.file(105, 5, "World.zip", b"world", "1.21.1");
    let downloads = tmp.join("downloads");
    fs::create_dir(&downloads).unwrap();
    Fixture {
        site,
        client: CurseForge::new(KEY).unwrap(),
        instances: Instances::at(tmp.join("instances")),
        dir: tmp.join("instances/fun"),
        downloads,
        tmp,
        _home: home,
    }
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    runtime.unwrap().block_on(future)
}

fn zip(path: &Path, entries: &[(&str, &[u8])]) -> PathBuf {
    let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (name, content) in entries {
        zip.start_file(*name, options).unwrap();
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap();
    path.to_path_buf()
}

/// Pairs of a project and a file; a file under 0 is optional.
fn manifest(version: &str, loader: &str, files: &[(u32, i64)]) -> Value {
    let files = files.iter().map(|(project, file)| {
        json!({"projectID": project, "fileID": file.abs(), "required": *file > 0})
    });
    json!({
        "minecraft": {"version": "1.21.1", "modLoaders": [{"id": loader, "primary": true}]},
        "manifestType": "minecraftModpack", "manifestVersion": 1, "name": "Fun",
        "version": version, "author": "someone", "files": files.collect::<Vec<_>>(),
        "overrides": "overrides",
    })
}

impl Fixture {
    fn pack(&self, version: &str, files: &[(u32, i64)], inside: &[(&str, &[u8])]) -> PathBuf {
        let manifest = manifest(version, "fabric-0.16.0", files).to_string();
        let mut entries = vec![("manifest.json", manifest.as_bytes())];
        entries.extend(inside);
        zip(&self.tmp.join(&format!("{version}.zip")), &entries)
    }

    fn import(&self, pack: &Path, downloads: bool) -> Result<CurseForgeImport, InstanceError> {
        let downloads = downloads.then_some(self.downloads.as_path());
        block_on(self.instances.import_curseforge(
            &self.client,
            pack,
            Some("fun"),
            downloads,
            |_, _| {},
        ))
    }

    fn mod_jar(&self, id: &str, version: &str) -> Vec<u8> {
        let about = json!({"schemaVersion": 1, "id": id, "version": version}).to_string();
        let entries = [("fabric.mod.json", about.as_bytes())];
        fs::read(zip(&self.tmp.join("mod.jar"), &entries)).unwrap()
    }

    fn update(&self, pack: &Path) -> PackPlan {
        let mut options = PackUpdateOptions::default();
        options.curseforge = Some(self.client.clone());
        block_on(self.instances.plan_pack_update("fun", pack, &options)).unwrap()
    }

    fn repair(&self, key: bool, downloads: bool) -> PackPlan {
        let mut options = PackRepairOptions::default();
        options.curseforge = key.then(|| self.client.clone());
        options.downloads = downloads.then(|| self.downloads.clone());
        block_on(self.instances.plan_pack_repair("fun", &options)).unwrap()
    }

    fn apply(&self, plan: &PackPlan) {
        block_on(self.instances.apply_pack(plan, |_| {})).unwrap();
    }

    fn files(&self) -> BTreeMap<String, String> {
        let mut all = BTreeMap::new();
        for folder in ["mods", "resourcepacks", "config"] {
            for entry in fs::read_dir(self.dir.join(folder)).into_iter().flatten() {
                let entry = entry.unwrap();
                let name = entry.file_name().into_string().unwrap();
                let content = fs::read(entry.path()).unwrap();
                let content = String::from_utf8_lossy(&content).into_owned();
                all.insert(format!("{folder}/{name}"), content);
            }
        }
        all
    }

    fn names(&self) -> Vec<String> {
        self.files().into_keys().collect()
    }

    fn awaited(&self) -> Vec<u32> {
        let awaited = self.instances.awaited_files("fun").into_iter();
        awaited.map(|id| id.file).collect()
    }
}

fn kept(plan: &PackPlan) -> Vec<(&str, KeptReason)> {
    plan.kept
        .iter()
        .map(|kept| (kept.path.as_str(), kept.reason))
        .collect()
}

#[test]
fn a_pack_becomes_an_instance_without_what_only_a_browser_may_download() {
    let f = fixture("cfp_import");
    let files = [
        (1, 101),
        (2, 102),
        (3, -103),
        (4, 104),
        (5, 105),
        (6, 106),
        (7, 107),
    ];
    f.site.project(7, 6, "unchecked");
    f.site.file(107, 7, "unchecked.jar", b"x", "1.21.1 Fabric");
    f.site.set(107, "hashes", json!([]));
    let inside: &[(&str, &[u8])] = &[
        ("overrides/config/a.toml", b"a"),
        ("overrides/rml.json", b"{}"),
        ("overrides/../../evil.txt", b"evil"),
    ];
    let pack = f.pack("1", &files, inside);
    assert!(is_curseforge_pack(&pack));

    let preview = f.instances.preview_curseforge(&f.client, &pack, None);
    let preview = block_on(preview).unwrap();
    assert_eq!(
        (preview.name.as_str(), preview.minecraft.as_str()),
        ("Fun", "1.21.1")
    );
    assert_eq!(preview.loader, Some((Loader::Fabric, "0.16.0".into())));
    let paths: Vec<&str> = preview.files.iter().map(|f| f.path.as_str()).collect();
    let expected = [
        "config/a.toml",
        "mods/one-101.jar",
        "mods/three-103.jar.disabled",
        "mods/two-102.jar",
        "resourcepacks/Look.zip",
    ];
    assert_eq!(paths, expected);
    assert_eq!(preview.blocked.len(), 1);
    assert!(!f.site.requests().iter().any(|r| r.contains("/files/1")));
    assert!(!f.dir.exists());

    let done = f.import(&pack, false).unwrap();
    assert_eq!(done.files, 4 + 1);
    let expected = [expected[0], expected[1], expected[2], expected[4]];
    let mut expected: Vec<&str> = expected.to_vec();
    expected.sort();
    assert_eq!(f.names(), expected);
    let page = "https://www.curseforge.com/minecraft/mc-mods/two/files/102";
    assert_eq!(done.blocked[0].page, page);
    let left_out: Vec<String> = done.left_out.iter().map(|s| s.to_string()).collect();
    assert_eq!(left_out.len(), 3);
    assert!(left_out[0].contains("World.zip"));
    assert!(left_out[1].contains("unchecked.jar") && left_out[1].contains("no SHA-1"));
    let gone = Skipped::Gone {
        project: 6,
        file: 106,
    };
    assert_eq!(done.left_out[2], gone);
    assert_eq!(f.awaited(), [102]);
    assert!(!f.tmp.join("evil.txt").exists());
    assert!(f.instances.is_from_curseforge("fun"));
    assert!(!f.instances.is_from_curseforge("none"));

    // Nothing that only the API told is stored
    let record = fs::read_to_string(f.dir.join("rml-pack.json")).unwrap();
    for word in ["http", "Project", "curseforge.com", "two-102"] {
        assert!(!record.contains(word), "{word}");
    }
    let record: Value = serde_json::from_str(&record).unwrap();
    assert_eq!(record["schema"], 2);
    let awaited = json!([{"project": 2, "file": 102, "required": true}]);
    assert_eq!(record["awaited"], awaited);
}

#[test]
fn a_pack_that_cannot_be_installed_costs_nothing() {
    let f = fixture("cfp_refused");
    let refused = |manifest: Value, name: &str| {
        let text = manifest.to_string();
        let pack = zip(&f.tmp.join(name), &[("manifest.json", text.as_bytes())]);
        f.import(&pack, false).unwrap_err().to_string()
    };
    // The same words as for an .mrpack
    let old = refused(manifest("1", "liteloader-1.12.2", &[(1, 101)]), "old.zip");
    assert_eq!(old, "unsupported mod loader: liteloader");
    let mut other = manifest("1", "fabric-0.16.0", &[]);
    other["manifestType"] = json!("something");
    assert!(refused(other, "kind.zip").contains("not of a Minecraft modpack"));
    let mut outside = manifest("1", "fabric-0.16.0", &[]);
    outside["overrides"] = json!("../..");
    assert!(refused(outside, "outside.zip").contains("unsafe path"));
    let mut minecraft = manifest("1", "fabric-0.16.0", &[]);
    minecraft["minecraft"]["version"] = json!("../1.21.1");
    assert!(refused(minecraft, "version.zip").contains("invalid version"));
    assert!(f.site.requests().is_empty());

    for name in ["../evil.jar", "a/../../evil.jar", ".rml", "C:evil.jar"] {
        f.site.set(101, "fileName", json!(name));
        let error = refused(manifest("1", "fabric-0.16.0", &[(1, 101)]), "name.zip");
        assert!(error.contains("unsafe file name"), "{name}: {error}");
    }
    assert!(!f.dir.exists());
    let left = fs::read_dir(f.tmp.join("instances")).into_iter().flatten();
    assert_eq!(left.count(), 0);

    let mrpack = zip(
        &f.tmp.join("a.mrpack"),
        &[("modrinth.index.json", b"{}"), ("manifest.json", b"{}")],
    );
    assert!(!is_curseforge_pack(&mrpack));
    assert!(!is_curseforge_pack(&f.tmp.join("none.zip")));
}

#[test]
fn a_failed_download_leaves_no_instance() {
    let f = fixture("cfp_failure");
    let pack = f.pack("1", &[(1, 101), (3, 103)], &[]);
    let path = "/files/103/three-103.jar".to_string();
    f.site.lock().fail.insert(path.clone(), (401, None));
    let error = f.import(&pack, false).unwrap_err();
    let refused = matches!(error, InstanceError::CurseForge(CurseForgeError::Refused));
    assert!(refused, "{error}");
    f.site.lock().fail.clear();
    f.site.lock().contents.insert(path, b"bad".to_vec());
    let error = f.import(&pack, false).unwrap_err().to_string();
    assert!(error.contains("hash mismatch"), "{error}");
    assert_eq!(fs::read_dir(f.tmp.join("instances")).unwrap().count(), 0);
}

#[test]
fn files_from_a_browser_finish_the_instance() {
    let f = fixture("cfp_browser");
    let pack = f.pack("1", &[(1, 101), (2, 102), (2, -112)], &[]);
    fs::write(f.downloads.join("two (1).jar"), "two 112").unwrap();
    let done = f.import(&pack, true).unwrap();
    assert_eq!(done.files, 2);
    assert_eq!(f.names(), ["mods/one-101.jar", "mods/two-112.jar.disabled"]);
    assert_eq!(f.awaited(), [102]);

    let plan = f.repair(true, true);
    assert!(plan.is_empty());
    assert_eq!(plan.blocked[0].file_id, 102);
    let plan = f.repair(false, true);
    assert!(plan.is_empty() && plan.blocked.is_empty());

    fs::write(f.downloads.join("x.crdownload"), "two 102").unwrap();
    let plan = f.repair(true, true);
    assert_eq!(plan.added, ["mods/two-102.jar"]);
    assert_eq!((plan.download, plan.blocked.len()), (0, 0));
    f.apply(&plan);
    assert_eq!(f.files()["mods/two-102.jar"], "two 102");
    assert!(f.names().contains(&"mods/two-112.jar.disabled".into()));
    assert!(f.awaited().is_empty());
    assert_eq!(fs::read_dir(&f.downloads).unwrap().count(), 2);
    let snapshots = f.instances.snapshots("fun").unwrap().list().unwrap();
    assert_eq!(snapshots[0].message.as_deref(), Some("before pack repair"));
    assert!(f.repair(true, true).is_empty());
}

#[test]
fn a_file_that_the_player_put_into_the_instance_counts() {
    let f = fixture("cfp_by_hand");
    let pack = f.pack("1", &[(1, 101), (2, 102)], &[]);
    f.import(&pack, false).unwrap();
    fs::write(f.dir.join("mods/two (1).jar"), "two 102").unwrap();
    let plan = f.repair(true, false);
    assert!(plan.blocked.is_empty());
    f.apply(&plan);
    assert_eq!(f.names(), ["mods/one-101.jar", "mods/two-102.jar"]);
    assert!(f.awaited().is_empty());
}

#[test]
fn missing_files_are_asked_for_again() {
    let f = fixture("cfp_missing");
    let pack = f.pack("1", &[(1, 101), (2, 102), (3, 103)], &[]);
    fs::write(f.downloads.join("two.jar"), "two 102").unwrap();
    f.import(&pack, true).unwrap();
    assert!(f.awaited().is_empty());
    fs::remove_file(f.dir.join("mods/one-101.jar")).unwrap();
    fs::remove_file(f.dir.join("mods/two-102.jar")).unwrap();

    let plan = f.repair(false, false);
    assert!(plan.is_empty());
    let needs = |path| (path, KeptReason::NeedsKey);
    let expected = [needs("mods/one-101.jar"), needs("mods/two-102.jar")];
    assert_eq!(kept(&plan), expected);

    let plan = f.repair(true, false);
    assert_eq!(plan.added, ["mods/one-101.jar"]);
    assert_eq!(kept(&plan), [("mods/two-102.jar", KeptReason::BrowserOnly)]);
    assert_eq!(plan.blocked.len(), 1);
    f.apply(&plan);
    f.apply(&f.repair(true, true));
    assert_eq!(f.names().len(), 3);

    fs::remove_file(f.dir.join("mods/one-101.jar")).unwrap();
    f.site.lock().files.retain(|file| file["id"] != 101);
    let plan = f.repair(true, true);
    assert_eq!(kept(&plan), [("mods/one-101.jar", KeptReason::Gone)]);
}

#[test]
fn a_file_that_curseforge_has_deleted_is_not_awaited() {
    let f = fixture("cfp_deleted");
    fs::write(f.downloads.join("two.jar"), "two 102").unwrap();
    f.import(&f.pack("1", &[(1, 101), (2, 102)], &[]), true)
        .unwrap();
    f.apply(&f.update(&f.pack("2", &[(1, 101), (2, 112)], &[])));
    assert_eq!(f.awaited(), [112]);

    // No answer does not mean that it is gone
    let mut options = PackRepairOptions::default();
    options.curseforge = Some(f.client.clone());
    let fails = || {
        let plan = block_on(f.instances.plan_pack_repair("fun", &options));
        assert!(matches!(plan, Err(PackError::CurseForge(_))), "{plan:?}");
    };
    for path in ["/v1/mods/files", "/v1/mods"] {
        for status in [401, 403, 404, 429, 500] {
            f.site.lock().fail.insert(path.into(), (status, None));
            fails();
        }
        f.site.lock().fail.clear();
        let nothing = b"{\"data\": []}".to_vec();
        f.site.lock().contents.insert(path.into(), nothing);
        f.site.lock().cut.insert(path.into(), 1);
        fails();
        f.site.lock().contents.remove(path);
    }
    assert!(f.repair(false, false).is_empty());

    f.site.lock().files.retain(|file| file["id"] != 112);
    let plan = f.repair(true, false);
    let (project, file) = (2, 112);
    assert_eq!(plan.left_out, [Skipped::Gone { project, file }]);
    assert!(!plan.is_empty());
    assert_eq!(f.awaited(), [112]);
    f.apply(&plan);
    assert!(f.awaited().is_empty());
    assert_eq!(f.names(), ["mods/one-101.jar", "mods/two-102.jar"]);
    let plan = f.repair(true, false);
    assert!(plan.is_empty() && plan.left_out.is_empty());
}

#[test]
fn an_update_tells_why_a_file_is_not_brought_back() {
    let f = fixture("cfp_reasons");
    let first = f.pack("1", &[(1, 101), (2, 102)], &[]);
    fs::write(f.downloads.join("two.jar"), "two 102").unwrap();
    f.import(&first, true).unwrap();
    // The player has other versions of both mods
    f.site
        .file(122, 2, "two-122.jar", b"two 122", "1.21.1 Fabric")
        .forbid(2);
    let mods = f.dir.join("mods");
    fs::remove_file(mods.join("one-101.jar")).unwrap();
    fs::remove_file(mods.join("two-102.jar")).unwrap();
    fs::write(mods.join("one-111.jar"), "one 111").unwrap();
    fs::write(mods.join("two-122.jar"), "two 122").unwrap();
    f.site.lock().files.retain(|file| file["id"] != 101);
    let plan = f.update(&f.pack("2", &[(1, 101), (2, 112)], &[]));
    let expected = [
        ("mods/one-101.jar", KeptReason::Gone),
        ("mods/two-102.jar", KeptReason::BrowserOnly),
    ];
    assert_eq!(kept(&plan), expected);
}

#[test]
fn an_instance_follows_the_pack() {
    let f = fixture("cfp_update");
    let config: &[(&str, &[u8])] = &[("overrides/config/a.toml", b"a")];
    let first = f.pack("1", &[(1, 101), (2, 102), (4, 104)], config);
    fs::write(f.downloads.join("two.jar"), "two 102").unwrap();
    f.import(&first, true).unwrap();
    fs::write(f.dir.join("mods/own.jar"), "own").unwrap();

    let config: &[(&str, &[u8])] = &[("overrides/config/a.toml", b"b")];
    let second = f.pack("2", &[(1, 111), (2, 112), (3, 113)], config);
    let options = PackUpdateOptions::default();
    let without_key = f.instances.plan_pack_update("fun", &second, &options);
    assert!(matches!(block_on(without_key), Err(PackError::NeedsKey)));

    let plan = f.update(&second);
    assert_eq!(
        (plan.from.version.as_str(), plan.to.version.as_str()),
        ("1", "2")
    );
    assert_eq!(plan.added, ["mods/three-113.jar"]);
    assert_eq!(plan.updated.len(), 2);
    assert_eq!(plan.removed, ["resourcepacks/Look.zip"]);
    assert_eq!(plan.blocked[0].file_id, 112);
    f.apply(&plan);
    let expected = [
        "config/a.toml",
        "mods/one-111.jar",
        "mods/own.jar",
        "mods/three-113.jar",
        "mods/two-102.jar",
    ];
    assert_eq!(f.names(), expected);
    assert_eq!(f.files()["config/a.toml"], "b");
    assert_eq!(f.awaited(), [112]);
    assert!(f.update(&second).is_empty());

    fs::write(f.downloads.join("new.jar"), "two 112").unwrap();
    let plan = f.repair(true, true);
    assert_eq!(plan.updated[0].file, "mods/two-102.jar");
    assert_eq!(plan.updated[0].new_file, "mods/two-112.jar");
    f.apply(&plan);
    assert!(f.names().contains(&"mods/two-112.jar".into()));
    assert!(!f.names().contains(&"mods/two-102.jar".into()));
    assert!(f.awaited().is_empty());
    assert!(f.update(&second).is_empty());

    // The file of the first one is only in the downloads now
    let mut options = PackUpdateOptions::default();
    options.curseforge = Some(f.client.clone());
    options.downloads = Some(f.downloads.clone());
    let plan = f.instances.plan_pack_update("fun", &first, &options);
    f.apply(&block_on(plan).unwrap());
    let expected = [
        "config/a.toml",
        "mods/one-101.jar",
        "mods/own.jar",
        "mods/two-102.jar",
        "resourcepacks/Look.zip",
    ];
    assert_eq!(f.names(), expected);
}

#[test]
fn the_new_file_comes_also_when_the_old_one_was_deleted() {
    // The versions of a mod can also share a name
    for (name, old, new) in [("cfp_versions", 102, 112), ("cfp_one_name", 122, 132)] {
        let f = fixture(name);
        let content = |file: i64| format!("two {file}");
        for file in [122, 132] {
            let bytes = content(file.into());
            f.site
                .file(file, 2, "two.jar", bytes.as_bytes(), "1.21.1 Fabric");
        }
        f.site.forbid(2);
        fs::write(f.downloads.join("old.jar"), content(old)).unwrap();
        f.import(&f.pack("1", &[(2, old)], &[]), true).unwrap();
        fs::remove_file(f.downloads.join("old.jar")).unwrap();
        f.apply(&f.update(&f.pack("2", &[(2, new)], &[])));
        assert_eq!(f.awaited().len(), 1);

        fs::remove_file(f.dir.join(&f.names()[0])).unwrap();
        fs::write(f.downloads.join("new.jar"), content(new)).unwrap();
        let plan = f.repair(true, true);
        assert_eq!((kept(&plan), plan.blocked.len()), (vec![], 0), "{name}");
        f.apply(&plan);
        let files: Vec<String> = f.files().into_values().collect();
        assert_eq!(files, [content(new)]);
        assert!(f.awaited().is_empty());
    }
}

#[test]
fn a_newer_mod_gives_way_to_that_of_the_pack() {
    let f = fixture("cfp_newer");
    let first = f.pack("1", &[(1, 101)], &[]);
    f.import(&first, false).unwrap();
    // Upgraded: known to CurseForge by its fingerprint
    fs::remove_file(f.dir.join("mods/one-101.jar")).unwrap();
    fs::write(f.dir.join("mods/one-new.jar"), "one 111").unwrap();
    assert!(f.repair(true, false).is_empty());
    f.site
        .file(121, 1, "one-121.jar", b"one 121", "1.21.1 Fabric");
    let second = f.pack("2", &[(1, 121)], &[]);
    let plan = f.update(&second);
    f.apply(&plan);
    assert_eq!(f.names(), ["mods/one-121.jar"]);
}

#[test]
fn a_mod_from_another_site_is_known_by_its_id() {
    let f = fixture("cfp_other_site");
    for (file, version) in [(121, "1"), (131, "3"), (141, "4")] {
        let (name, jar) = (format!("one-{file}.jar"), f.mod_jar("one", version));
        f.site.file(file, 1, &name, &jar, "1.21.1 Fabric");
    }
    f.import(&f.pack("1", &[(1, 121)], &[]), false).unwrap();
    // CurseForge does not know this file
    let mods = f.dir.join("mods");
    let upgrade = |from: &str| {
        fs::remove_file(mods.join(from)).unwrap();
        fs::write(mods.join("one-other.jar"), f.mod_jar("one", "2")).unwrap();
    };
    upgrade("one-121.jar");
    for key in [true, false] {
        let plan = f.repair(key, false);
        assert!(plan.is_empty() && plan.kept.is_empty(), "{plan:?}");
    }
    let mut options = PackRepairOptions::default();
    options.curseforge = Some(f.client.clone());
    options.files = vec!["mods/one-121.jar".into()];
    let plan = block_on(f.instances.plan_pack_repair("fun", &options)).unwrap();
    assert_eq!(plan.updated[0].file, "mods/one-other.jar");
    assert_eq!(plan.updated[0].new_file, "mods/one-121.jar");

    let second = f.pack("2", &[(1, 131)], &[]);
    let plan = f.update(&second);
    assert_eq!(kept(&plan), []);
    assert_eq!(plan.replaced[0].path, "mods/one-other.jar");
    assert_eq!(plan.replaced[0].reason, ReplacedReason::OtherVersion);
    f.apply(&plan);
    assert_eq!(f.names(), ["mods/one-131.jar"]);
    assert!(f.update(&second).is_empty());

    upgrade("one-131.jar");
    assert!(f.repair(true, false).is_empty());
    fs::write(mods.join("one-other.jar"), f.mod_jar("more", "2")).unwrap();
    assert_eq!(f.repair(true, false).added, ["mods/one-131.jar"]);
    let plan = f.update(&f.pack("3", &[(1, 141)], &[]));
    assert_eq!(kept(&plan), [("mods/one-141.jar", KeptReason::Deleted)]);
}

#[test]
fn a_mod_with_the_name_of_a_file_of_the_pack_is_not_that_file() {
    let f = fixture("cfp_occupied");
    f.import(&f.pack("1", &[(1, 101)], &[]), false).unwrap();
    let mods = f.dir.join("mods");
    fs::write(mods.join("three-113.jar"), f.mod_jar("own", "1")).unwrap();
    let plan = f.update(&f.pack("2", &[(1, 111), (3, 113)], &[]));
    assert_eq!(kept(&plan), [("mods/three-113.jar", KeptReason::Occupied)]);
    f.apply(&plan);
    fs::remove_file(mods.join("three-113.jar")).unwrap();
    fs::write(mods.join("own.jar"), f.mod_jar("own", "2")).unwrap();
    assert_eq!(f.repair(true, false).added, ["mods/three-113.jar"]);
}

#[test]
fn a_mod_for_a_browser_replaces_that_of_another_site() {
    let f = fixture("cfp_other_browser");
    let jar = f.mod_jar("two", "1");
    f.site.file(122, 2, "two-122.jar", &jar, "1.21.1 Fabric");
    f.site.forbid(2);
    f.import(&f.pack("1", &[(2, 122)], &[]), false).unwrap();
    let other = f.dir.join("mods/two-other.jar");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(other, f.mod_jar("two", "2")).unwrap();
    fs::write(f.downloads.join("two.jar"), jar).unwrap();
    f.apply(&f.repair(true, true));
    assert_eq!(f.names(), ["mods/two-122.jar"]);
}

#[test]
fn updates_are_found_by_the_archive() {
    let f = fixture("cfp_online");
    f.site.project(7, 4471, "fun-pack").project(8, 6, "fun-mod");
    let first = f.pack("1", &[(1, 101)], &[]);
    let second = f.pack("2", &[(1, 111)], &[]);
    let content = |path: &Path| fs::read(path).unwrap();
    f.site
        .file(701, 7, "Fun-1.zip", &content(&first), "1.21.1 Fabric")
        .file(702, 7, "Fun-2.zip", &content(&second), "1.21.1 Fabric")
        .file(703, 7, "Fun-3.zip", b"later", "1.21.4 Fabric");
    let find = |name: &str, wanted: Option<&str>| {
        block_on(find_curseforge_pack(
            &f.client,
            name,
            wanted,
            ReleaseType::Release,
        ))
    };
    assert_eq!(find("fun-pack", None).unwrap().1.id, 703);
    assert_eq!(find("7", Some("v702")).unwrap().1.id, 702);
    let (project, file) = find("fun-pack", Some("701")).unwrap();
    assert!(matches!(
        find("8", None),
        Err(PackError::NotAModpack { .. })
    ));
    assert!(matches!(
        find("fun-pack", Some("v9")),
        Err(PackError::NoSuchVersion { .. })
    ));
    let error = find("fun-mod", None).unwrap_err();
    assert!(matches!(
        error,
        PackError::CurseForge(CurseForgeError::NotFound(_))
    ));

    let download = |downloads| {
        let dir = f.tmp.path();
        block_on(download_curseforge_pack(
            &f.client, &project, &file, dir, downloads,
        ))
    };
    let archive = download(None).unwrap();
    f.import(&archive, false).unwrap();
    let update = |name: &str| {
        let channel = ReleaseType::Release;
        block_on(f.instances.curseforge_update(&f.client, name, channel))
    };
    f.site.lock().seen.clear();
    let updates = update("fun").unwrap();
    // The files for this Minecraft and for later ones together
    let of_files = |request: &String| request.ends_with("/v1/mods/files");
    let requests = f.site.requests();
    let asked = requests.iter().filter(|request| of_files(request));
    assert_eq!(asked.count(), 1, "{requests:?}");
    assert_eq!((updates.current.id, updates.project.id), (701, 7));
    assert_eq!(updates.update.unwrap().id, 702);
    assert_eq!(updates.later_minecraft.unwrap().id, 703);
    let modrinth = f
        .instances
        .pack_update("fun", rmlib::extra::modrinth::VersionType::Release);
    assert!(matches!(
        block_on(modrinth),
        Err(PackError::NotOnModrinth(_))
    ));

    f.apply(&f.update(&second));
    assert!(update("fun").unwrap().update.is_none());
    f.site.lock().files.retain(|file| file["modId"] != 7);
    assert!(matches!(update("fun"), Err(PackError::NotOnCurseForge(_))));
}

#[test]
fn a_pack_itself_can_be_for_a_browser_only() {
    let f = fixture("cfp_pack_blocked");
    f.site.project(7, 4471, "fun-pack");
    f.site.file(701, 7, "Fun.zip", b"zip", "1.21.1 Fabric");
    f.site.file(702, 7, "Old.zip", b"zip", "1.12.2 LiteLoader");
    f.site.forbid(7);
    let download = |file, downloads| {
        block_on(async {
            let project = f.client.project(7).await.unwrap();
            let file = f.client.file(7, file).await.unwrap();
            download_curseforge_pack(&f.client, &project, &file, f.tmp.path(), downloads).await
        })
    };
    let error = download(701, None).unwrap_err().to_string();
    assert!(error.contains("lets only a browser download it"), "{error}");
    fs::write(f.downloads.join("a.zip"), "zip").unwrap();
    let found = download(701, Some(&f.downloads)).unwrap();
    assert_eq!(found, f.downloads.join("a.zip"));
    let error = download(702, None).unwrap_err().to_string();
    assert_eq!(error, "unsupported mod loader: liteloader");
}
