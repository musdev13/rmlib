#![cfg(all(
    feature = "curseforge",
    feature = "modrinth",
    feature = "instances",
    feature = "fabric",
    feature = "resman-mods"
))]

#[path = "common/catalog.rs"]
mod catalog;
mod common;
#[path = "common/curseforge.rs"]
mod curseforge;

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use catalog::Catalog;
use common::{HomeGuard, TempDir};
use curseforge::{KEY, Site};
use rmlib::extra::curseforge::{CurseForge, CurseForgeError, ReleaseType, fingerprint};
use rmlib::extra::instances::{
    Instances, ModSource, Problem, UpgradeError, UpgradeKind, UpgradeOptions, UpgradePlan,
};
use rmlib::extra::modrinth::hash;
use rmlib::extra::profiles::InstanceConfig;
use serde_json::{Value, json};

struct Fixture {
    site: Site,
    client: CurseForge,
    catalog: Arc<Mutex<Catalog>>,
    instances: Instances,
    dir: PathBuf,
    downloads: PathBuf,
    // Holds the environment lock, which also covers the API variables
    _home: HomeGuard,
    _tmp: TempDir,
}

fn mod_jar(id: &str, more: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("fabric.mod.json", options).unwrap();
    let text = json!({"schemaVersion": 1, "id": id, "version": "1.0.0", "description": more});
    zip.write_all(text.to_string().as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

/// Mod A is on Modrinth, mod 1 on CurseForge: both have a newer version. The new one of
/// mod 1 needs the mods 2 and 3; 3 is on both sites and installed.
fn fixture(name: &str) -> Fixture {
    let tmp = TempDir::new(name);
    let home = HomeGuard::new(tmp.path());
    let mut catalog = Catalog::default();
    catalog.version("a1", "A", 1, "a-1.jar", json!([]));
    catalog.version("a2", "A", 2, "a-2.jar", json!([]));
    catalog.latest.insert("a1".into(), "a2".into());
    catalog.version("t1", "T", 1, "three.jar", json!([]));
    let catalog = Arc::new(Mutex::new(catalog));
    // SAFETY: every test holds the environment lock of `HomeGuard`
    unsafe { std::env::set_var("RML_MODRINTH_API", catalog::serve(Arc::clone(&catalog))) };
    let site = Site::start();
    site.project(1, 6, "one")
        .project(2, 6, "two")
        .project(3, 6, "three");
    let fits = "1.21.1 Fabric";
    site.file(11, 1, "one-11.jar", b"one 11", fits);
    site.file(12, 1, "one-12.jar", b"one 12", fits);
    site.file(21, 2, "two-21.jar", b"two 21", fits);
    site.file(31, 3, "three.jar", b"three.jar", fits);
    site.requires(12, &[2, 3]);

    let instances = Instances::at(tmp.join("instances"));
    let config = InstanceConfig {
        version_id: Some("1.21.1".into()),
        fabric: Some("0.16.0".into()),
        ..Default::default()
    };
    let instance = instances.create("fun", &config).unwrap();
    let mods = instance.dir.join("mods");
    fs::create_dir_all(&mods).unwrap();
    for (name, content) in [
        ("a-1.jar", "a-1.jar"),
        ("one-11.jar", "one 11"),
        ("three.jar", "three.jar"),
        ("own.jar", "own"),
    ] {
        fs::write(mods.join(name), content).unwrap();
    }
    let downloads = tmp.join("downloads");
    fs::create_dir(&downloads).unwrap();
    Fixture {
        site,
        client: CurseForge::new(KEY).unwrap(),
        catalog,
        instances,
        dir: instance.dir,
        downloads,
        _home: home,
        _tmp: tmp,
    }
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    runtime.unwrap().block_on(future)
}

impl Fixture {
    fn options(&self, downloads: bool) -> UpgradeOptions {
        let mut options = UpgradeOptions::default();
        options.curseforge = Some(self.client.clone());
        options.downloads = downloads.then(|| self.downloads.clone());
        options
    }

    fn plan(&self, options: &UpgradeOptions) -> UpgradePlan {
        block_on(self.instances.plan_upgrade("fun", options)).unwrap()
    }

    fn install(
        &self,
        wanted: &[(u32, Option<u32>)],
        downloads: bool,
    ) -> Result<UpgradePlan, UpgradeError> {
        let downloads = downloads.then_some(self.downloads.as_path());
        block_on(self.instances.plan_curseforge_install(
            &self.client,
            "fun",
            wanted,
            ReleaseType::Release,
            downloads,
        ))
    }

    fn apply(&self, plan: &UpgradePlan, force: bool) -> Result<(usize, usize), UpgradeError> {
        let report = block_on(self.instances.apply_upgrade(plan, force, |_| {}))?;
        Ok((report.upgraded, report.added))
    }

    /// A mod with a file that is not named after its content.
    fn add_to_modrinth(&self, id: &str, project: &str, name: &str, content: Vec<u8>) {
        let mut catalog = self.catalog.lock().unwrap();
        catalog.version(id, project, 1, name, json!([]));
        let hashes = json!({
            "sha1": hash::sha1_bytes(&content), "sha512": hash::sha512_bytes(&content),
        });
        let file = json!({
            "filename": name, "primary": true, "url": format!("BASE/files/{name}"),
            "hashes": hashes,
        });
        catalog.set(id, "files", json!([file]));
        catalog.files.insert(format!("/files/{name}"), content);
    }

    fn let_a_need(&self, project: &str) {
        let needs = json!([{"project_id": project, "dependency_type": "required"}]);
        let mut catalog = self.catalog.lock().unwrap();
        catalog.set("a2", "dependencies", needs);
    }

    fn mods(&self) -> Vec<String> {
        let entries = fs::read_dir(self.dir.join("mods")).unwrap();
        let names = entries.map(|e| e.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<String> = names.collect();
        names.sort();
        names
    }

    fn put(&self, name: &str, content: &[u8]) {
        fs::write(self.dir.join("mods").join(name), content).unwrap();
    }
}

fn upgrades(plan: &UpgradePlan) -> Vec<(&str, &str, ModSource)> {
    plan.upgrades
        .iter()
        .map(|u| (u.file.as_str(), u.new_file.as_str(), u.source))
        .collect()
}

fn added(plan: &UpgradePlan) -> Vec<(&str, &str, ModSource)> {
    plan.added
        .iter()
        .map(|a| (a.file.as_str(), a.needed_by.as_str(), a.source))
        .collect()
}

#[test]
fn curseforge_is_asked_about_what_modrinth_does_not_know() {
    let f = fixture("cfu_both");
    let plan = f.plan(&f.options(false));
    let expected = [
        ("a-1.jar", "a-2.jar", ModSource::Modrinth),
        ("one-11.jar", "one-12.jar", ModSource::CurseForge),
    ];
    assert_eq!(upgrades(&plan), expected);
    assert_eq!(plan.upgrades[1].from_version, "v11");
    assert_eq!(plan.upgrades[1].project_id, "1");
    let expected = [("two-21.jar", "one-12.jar", ModSource::CurseForge)];
    assert_eq!(added(&plan), expected);
    assert_eq!(plan.unknown, ["own.jar"]);
    assert!(plan.asked_curseforge && plan.curseforge_error.is_none());
    assert!(plan.problems.is_empty() && plan.blocked.is_empty());

    // The others only to see whether they are what a mod needs
    let mut asked = f.site.lock().prints.clone();
    asked[0].sort();
    let print = |content: &[u8]| u64::from(fingerprint(content));
    let mut expected = [print(b"one 11"), print(b"own")];
    expected.sort();
    assert_eq!(asked[0], expected);
    assert_eq!(asked.len(), 2);

    assert_eq!(f.apply(&plan, false).unwrap(), (2, 1));
    let expected = [
        "a-2.jar",
        "one-12.jar",
        "own.jar",
        "three.jar",
        "two-21.jar",
    ];
    assert_eq!(f.mods(), expected);
    assert!(f.plan(&f.options(false)).is_empty());
}

#[test]
fn modrinth_works_without_curseforge() {
    let f = fixture("cfu_without");
    let plan = f.plan(&UpgradeOptions::default());
    assert_eq!(plan.upgrades.len(), 1);
    assert_eq!(plan.unknown, ["one-11.jar", "own.jar"]);
    assert!(!plan.asked_curseforge);
    assert!(f.site.requests().is_empty());

    for (path, code, reason) in [
        ("/v1/fingerprints/432", 403, "refused the API key"),
        ("/v1/mods", 429, "too many requests"),
        ("/v1/mods/files", 500, "status 500"),
    ] {
        f.site.lock().fail.insert(path.into(), (code, None));
        let plan = f.plan(&f.options(false));
        assert_eq!(upgrades(&plan).len(), 1, "{path}");
        assert_eq!(plan.unknown, ["one-11.jar", "own.jar"]);
        assert!(plan.curseforge_error.unwrap().contains(reason));
        f.site.lock().fail.clear();
    }
}

#[test]
fn a_file_for_a_browser_is_named_and_taken_from_the_downloads() {
    let f = fixture("cfu_blocked");
    f.site.forbid(1).forbid(2);
    let plan = f.plan(&f.options(true));
    assert_eq!(plan.upgrades.len(), 1);
    assert_eq!((plan.blocked.len(), plan.blocked[0].file_id), (1, 12));
    assert!(plan.problems.is_empty());

    fs::write(f.downloads.join("one-12 (1).jar"), "one 12").unwrap();
    let plan = f.plan(&f.options(true));
    assert_eq!(plan.upgrades.len(), 2);
    assert_eq!((plan.blocked.len(), plan.blocked[0].file_id), (1, 21));
    let problem = "one-12.jar requires Project two (2), which cannot be installed";
    assert_eq!(plan.problems[0].to_string(), problem);

    fs::write(f.downloads.join("two.jar"), "two 21").unwrap();
    let plan = f.plan(&f.options(true));
    assert!(plan.problems.is_empty() && plan.blocked.is_empty());
    assert_eq!(f.apply(&plan, false).unwrap(), (2, 1));
    assert!(f.mods().contains(&"two-21.jar".into()));
    assert_eq!(fs::read_dir(&f.downloads).unwrap().count(), 2);

    let plan = f.install(&[(1, Some(11))], true).unwrap();
    assert_eq!(plan.blocked[0].file_id, 11);
    fs::write(f.downloads.join("old.jar"), "one 11").unwrap();
    let plan = f.install(&[(1, Some(11))], true).unwrap();
    fs::write(f.downloads.join("old.jar"), "one 99").unwrap();
    assert!(f.apply(&plan, false).is_err());
    assert!(f.mods().contains(&"one-12.jar".into()));
}

#[test]
fn a_wrong_or_cut_download_changes_nothing() {
    let f = fixture("cfu_wrong");
    let before = f.mods();
    let plan = f.plan(&f.options(false));
    let path = "/files/12/one-12.jar".to_string();
    f.site.lock().contents.insert(path, b"bad".to_vec());
    let error = f.apply(&plan, false).unwrap_err();
    let mismatch = matches!(
        error,
        UpgradeError::CurseForge(CurseForgeError::HashMismatch { .. })
    );
    assert!(mismatch, "{error}");
    assert_eq!(f.mods(), before);
}

#[test]
fn another_file_with_the_same_fingerprint_is_not_it() {
    let f = fixture("cfu_collision");
    // White space does not count
    f.put("one-11.jar", b"one\n11");
    let plan = f.plan(&f.options(false));
    assert_eq!(plan.unknown, ["one-11.jar", "own.jar"]);
}

#[test]
fn only_fitting_and_newer_files_are_taken() {
    let f = fixture("cfu_fits");
    f.put("two-20.jar", b"two 20");
    f.put("four.jar.disabled", b"four 41");
    f.site
        .project(4, 6, "four")
        .file(20, 2, "two-20.jar", b"two 20", "1.20.1 Fabric")
        .file(41, 4, "four-41.jar", b"four 41", "1.21.1 Fabric")
        .file(42, 4, "four-42.jar", b"four 42", "1.21.1 Fabric")
        .file(43, 4, "four-43.jar", b"four 43", "1.21.1 NeoForge")
        .file(44, 4, "four-44.jar", b"four 44", "1.21.4 Fabric");
    f.site.set(12, "releaseType", json!(2));
    f.site.set(21, "isAvailable", json!(false));
    let plan = f.plan(&f.options(false));
    let four = (
        "four.jar.disabled",
        "four-42.jar.disabled",
        ModSource::CurseForge,
    );
    assert_eq!(upgrades(&plan)[1..], [four]);
    assert_eq!(plan.up_to_date, ["three.jar", "one-11.jar"]);
    assert_eq!(plan.skipped[0].file, "two-20.jar");
    let reason = "no newer version for Minecraft 1.21.1 with fabric";
    assert_eq!(plan.skipped[0].reason, reason);

    let mut options = f.options(false);
    options.channel = rmlib::extra::modrinth::VersionType::Beta;
    options.files = vec!["one-11.jar".into()];
    let plan = f.plan(&options);
    assert_eq!(upgrades(&plan).len(), 1);
    // Mod 2 is there, though in a version for another game
    assert!(plan.added.is_empty() && plan.problems.is_empty());
}

#[test]
fn dependencies_that_cannot_be_met_are_problems() {
    let f = fixture("cfu_problems");
    f.site.project(4, 6, "forge-only").project(5, 12, "pack");
    f.site.file(41, 4, "four.jar", b"four", "1.21.1 NeoForge");
    f.site
        .set(12, "gameVersions", json!(["1.21.1", "Fabric", "NeoForge"]));
    f.site.requires(12, &[3, 4, 5, 404]);
    fs::rename(
        f.dir.join("mods/three.jar"),
        f.dir.join("mods/three.jar.disabled"),
    )
    .unwrap();
    let plan = f.plan(&f.options(false));
    let problems: Vec<String> = plan.problems.iter().map(|p| p.to_string()).collect();
    let expected = [
        "one-12.jar requires three.jar.disabled, which is disabled",
        "one-12.jar requires Project pack (5), which cannot be installed",
        "one-12.jar requires project 404, which cannot be installed",
    ];
    assert_eq!(problems, expected);
    assert_eq!(plan.other_loaders[0].title, "Project forge-only");
    assert!(matches!(
        f.apply(&plan, false),
        Err(UpgradeError::Blocked(_))
    ));

    f.site.project(6, 6, "six");
    f.site.file(61, 6, "six.jar", b"six", "1.21.1 Fabric");
    f.put("six.jar", b"six");
    let breaks = json!([{"modId": 6, "relationType": 5}]);
    f.site.set(12, "dependencies", breaks);
    let plan = f.plan(&f.options(false));
    let expected = [Problem::Incompatible {
        file: "one-12.jar".into(),
        other: "six.jar".into(),
    }];
    assert_eq!(plan.problems, expected);
}

#[test]
fn a_mod_that_is_there_from_modrinth_is_not_added_twice() {
    let f = fixture("cfu_twice");
    // The same mod, but not the same file
    f.put("two-modrinth.jar", &mod_jar("two", "from Modrinth"));
    let two = mod_jar("two", "from CurseForge");
    f.site.lock().files.retain(|file| file["id"] != 21);
    f.site.file(22, 2, "two-22.jar", &two, "1.21.1 Fabric");
    let plan = f.plan(&f.options(false));
    assert_eq!(plan.added.len(), 1);
    assert_eq!(f.apply(&plan, false).unwrap(), (2, 0));
    assert!(!f.mods().contains(&"two-22.jar".into()));

    let plan = f.install(&[(2, None)], false).unwrap();
    let Err(UpgradeError::Blocked(problems)) = f.apply(&plan, false) else {
        panic!("it is there already");
    };
    let expected = Problem::SameMod {
        file: "two-22.jar".into(),
        other: "two-modrinth.jar".into(),
    };
    assert_eq!(problems, [expected]);
    f.apply(&plan, true).unwrap();
    assert!(f.mods().contains(&"two-22.jar".into()));
}

#[test]
fn a_mod_that_is_there_from_curseforge_is_not_added_twice() {
    let f = fixture("cfu_twice_too");
    let (ours, theirs) = (mod_jar("five", "CurseForge"), mod_jar("five", "Modrinth"));
    f.put("five-cf.jar", &ours);
    f.site.project(5, 6, "five");
    f.site.file(51, 5, "five-cf.jar", &ours, "1.21.1 Fabric");
    f.add_to_modrinth("f1", "F", "five-1.jar", theirs);
    f.let_a_need("F");
    let plan = f.plan(&f.options(false));
    assert!(plan.problems.is_empty());
    assert_eq!(f.apply(&plan, false).unwrap(), (2, 1));
    assert!(f.mods().contains(&"five-cf.jar".into()));
    assert!(!f.mods().contains(&"five-1.jar".into()), "{:?}", f.mods());
}

#[test]
fn what_mods_of_both_sites_need_is_added_once() {
    let f = fixture("cfu_shared");
    f.site.lock().files.retain(|file| file["id"] != 21);
    f.site
        .file(21, 2, "two-21.jar", b"two-21.jar", "1.21.1 Fabric");
    f.add_to_modrinth("w1", "W", "two-21.jar", b"two-21.jar".to_vec());
    f.let_a_need("W");
    let plan = f.plan(&f.options(false));
    assert_eq!(plan.problems, []);
    let expected = [("two-21.jar", "a-2.jar", ModSource::Modrinth)];
    assert_eq!(added(&plan), expected);
    assert_eq!(f.apply(&plan, false).unwrap(), (2, 1));
}

#[test]
fn of_two_files_of_one_new_mod_that_of_modrinth_is_added() {
    let f = fixture("cfu_shared_apart");
    let (ours, theirs) = (mod_jar("two", "CurseForge"), mod_jar("two", "Modrinth"));
    f.site.lock().files.retain(|file| file["id"] != 21);
    f.site.file(21, 2, "two-21.jar", &ours, "1.21.1 Fabric");
    f.add_to_modrinth("w1", "W", "w-1.jar", theirs);
    f.let_a_need("W");
    let plan = f.plan(&f.options(false));
    assert_eq!(plan.added.len(), 2);
    assert_eq!(f.apply(&plan, false).unwrap(), (2, 1));
    assert!(f.mods().contains(&"w-1.jar".into()));
    assert!(!f.mods().contains(&"two-21.jar".into()));
}

#[test]
fn on_quilt_its_own_build_is_preferred() {
    let f = fixture("cfu_quilt");
    let config = json!({"version_id": "1.21.1", "quilt": "0.27.0"});
    fs::write(f.dir.join("rml.json"), config.to_string()).unwrap();
    let build = |id: u32, project: u32, loader: &str| {
        let name = format!("mod-{}-{project}.jar", loader.to_lowercase());
        let versions = format!("1.21.1 {loader}");
        f.site
            .file(id, project, &name, name.as_bytes(), &versions)
            .set(id, "displayName", json!(format!("Mod {project} {loader}")));
    };
    f.site.project(4, 6, "four");
    // The Fabric build came later
    build(41, 4, "Quilt");
    build(42, 4, "Fabric");
    f.put("mod-quilt-4.jar", b"mod-quilt-4.jar");
    f.site.project(5, 6, "five");
    build(51, 5, "Quilt");
    build(52, 5, "Fabric");
    let plan = f.plan(&f.options(false));
    assert!(plan.up_to_date.contains(&"mod-quilt-4.jar".into()));
    let plan = f.install(&[(5, None)], false).unwrap();
    assert_eq!(plan.added[0].file, "mod-quilt-5.jar");
}

#[test]
fn a_mod_is_added_with_what_it_needs() {
    let f = fixture("cfu_install");
    fs::remove_file(f.dir.join("mods/one-11.jar")).unwrap();
    let plan = f.install(&[(1, None), (2, None)], false).unwrap();
    let expected = [
        ("one-12.jar", "", ModSource::CurseForge),
        ("two-21.jar", "", ModSource::CurseForge),
    ];
    assert_eq!(added(&plan), expected);
    // Modrinth has no part in it
    f.catalog.lock().unwrap().versions.clear();
    assert_eq!(f.apply(&plan, false).unwrap(), (0, 2));

    let plan = f.install(&[(1, None)], false).unwrap();
    assert!(plan.is_empty());
    assert_eq!(plan.skipped[0].reason, "already installed");
    let plan = f.install(&[(1, Some(11))], false).unwrap();
    let expected = [("one-12.jar", "one-11.jar", ModSource::CurseForge)];
    assert_eq!(upgrades(&plan), expected);
    f.apply(&plan, false).unwrap();
    assert!(f.mods().contains(&"one-11.jar".into()));

    f.site.project(4, 4471, "pack").project(5, 6, "none");
    let refused = |id| f.install(&[(id, None)], false).unwrap_err().to_string();
    assert!(refused(4).contains("Project pack is a modpack, not a mod"));
    assert!(refused(5).contains("Project none for Minecraft 1.21.1 with fabric"));
    assert!(refused(404).contains("not found on CurseForge: 404"));
}

#[test]
fn packs_are_known_to_curseforge_too() {
    let f = fixture("cfu_packs");
    let packs = f.dir.join("resourcepacks");
    fs::create_dir(&packs).unwrap();
    fs::write(packs.join("look-1.zip"), "look 1").unwrap();
    f.site
        .project(4, 12, "look")
        .file(41, 4, "look-1.zip", b"look 1", "1.21.1")
        .file(42, 4, "look-2.zip", b"look 2", "1.21.1");
    f.site.requires(42, &[1]);
    let mut options = f.options(false);
    options.kind = UpgradeKind::ResourcePacks;
    let plan = f.plan(&options);
    let expected = [("look-1.zip", "look-2.zip", ModSource::CurseForge)];
    assert_eq!(upgrades(&plan), expected);
    assert!(plan.added.is_empty());
    f.apply(&plan, false).unwrap();
    assert!(packs.join("look-2.zip").is_file());
}

#[test]
fn the_source_is_told_in_json_words() {
    let words = [ModSource::Modrinth, ModSource::CurseForge].map(ModSource::as_str);
    assert_eq!(json!(words), Value::from(vec!["modrinth", "curseforge"]));
    assert_eq!(ModSource::CurseForge.to_string(), "CurseForge");
}
