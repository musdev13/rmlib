#![cfg(feature = "instances")]

mod common;

use std::fs;
use std::path::Path;

use common::{HomeGuard, TempDir, write_file};
use rmlib::extra::instances::{
    CleanCategory, CleanDirs, CleanOptions, Instances, clean, plan_cleanup,
};
use rmlib::extra::profiles::InstanceConfig;

const USED: &str = "aa00000000000000000000000000000000000001";
const OTHER: &str = "bb00000000000000000000000000000000000002";
const ORPHAN: &str = "cc00000000000000000000000000000000000003";

struct Tree {
    tmp: TempDir,
    instances: Instances,
    dirs: CleanDirs,
}

fn library(name: &str) -> serde_json::Value {
    serde_json::json!({"name": format!("g:{name}:1")})
}

fn jar(name: &str) -> String {
    format!("libs/g/{name}/1/{name}-1.jar")
}

impl Tree {
    fn new(prefix: &str) -> Self {
        let tmp = TempDir::new(prefix);
        let root = tmp.path().canonicalize().unwrap();
        let dirs = CleanDirs {
            versions: root.join("versions"),
            libs: root.join("libs"),
            assets: root.join("assets"),
            runtime: root.join("runtime"),
            auth: root.join("auth"),
        };
        let tree = Self {
            instances: Instances::at(root.join("instances")),
            tmp,
            dirs,
        };
        tree.version("used", "one", USED, "java-runtime-used");
        tree.version("other", "two", OTHER, "java-runtime-other");
        for name in ["one", "two", "orphan"] {
            tree.write(&jar(name), name);
        }
        for id in ["used", "other", "gone"] {
            tree.write(&format!("libs/natives/{id}/a.so"), "so");
        }
        tree.write("libs/authlib-injector.jar", "ely");
        tree.write(
            "assets/objects/cc/cc00000000000000000000000000000000000003",
            "x",
        );
        tree.write("assets/objects/cc/notes.txt", "mine");
        for java in [
            "java-runtime-used",
            "java-runtime-other",
            "java-runtime-orphan",
        ] {
            tree.write(&format!("runtime/{java}/.version"), "1");
            tree.write(&format!("runtime/{java}/bin/java"), "java");
        }
        // Not installed by the launcher
        tree.write("runtime/my-jdk/bin/java", "java");
        tree.write(
            "versions/modloaders/fabric/used/1.json",
            r#"{"inheritsFrom":"used","mainClass":"Main","libraries":[{"name":"g:loader:1"}]}"#,
        );
        tree.write("libs/modloaders/fabric/g/loader/1/loader-1.jar", "l");
        tree.write("libs/modloaders/fabric/g/old/1/old-1.jar", "o");
        let config = InstanceConfig {
            version_id: Some("used".into()),
            fabric: Some("1".into()),
            ..Default::default()
        };
        tree.instances.create("fun", &config).unwrap();
        tree.write("instances/fun/saves/world/level.dat", "world");
        tree
    }

    fn write(&self, path: &str, content: &str) {
        write_file(&self.tmp.join(path), content.as_bytes());
    }

    fn version(&self, id: &str, lib: &str, object: &str, java: &str) {
        let json = serde_json::json!({
            "id": id, "libraries": [library(lib)], "assetIndex": {"id": id},
            "javaVersion": {"component": java, "majorVersion": 99},
            "downloads": {"client": {
                "url": "http://127.0.0.1:9/client.jar",
                // Of the content `client`
                "sha1": "d2a04d71301a8915217dd5faf81d12cffd6cd958",
            }},
        });
        self.write(&format!("versions/{id}/{id}.json"), &json.to_string());
        self.write(&format!("versions/{id}/{id}.jar"), "client");
        let index = serde_json::json!({"objects": {"a": {"hash": object, "size": 1}}});
        self.write(&format!("assets/indexes/{id}.json"), &index.to_string());
        self.write(&format!("assets/objects/{}/{object}", &object[..2]), "a");
    }

    fn has(&self, path: &str) -> bool {
        self.tmp.join(path).exists()
    }

    fn planned(&self, versions: bool) -> Vec<String> {
        let plan = plan_cleanup(&self.instances, &self.dirs, &options(versions)).unwrap();
        let root = self.tmp.path().canonicalize().unwrap();
        plan.items
            .iter()
            .map(|item| {
                let path = item.path.strip_prefix(&root).unwrap();
                path.to_string_lossy().replace('\\', "/")
            })
            .collect()
    }

    fn refused(&self) -> Vec<CleanCategory> {
        let plan = plan_cleanup(&self.instances, &self.dirs, &options(true)).unwrap();
        plan.refused.into_iter().map(|r| r.0).collect()
    }
}

fn options(versions: bool) -> CleanOptions {
    let mut options = CleanOptions::default();
    options.versions = versions;
    options
}

#[test]
fn only_what_nothing_needs_is_removed() {
    let tree = Tree::new("clean_basic");
    let _home = HomeGuard::new(&tree.tmp.join("home"));
    // Installed versions stay without the flag, with all they need
    let mut planned = tree.planned(false);
    planned.sort();
    assert_eq!(
        planned,
        [
            format!("assets/objects/cc/{ORPHAN}"),
            jar("orphan"),
            "libs/modloaders/fabric/g/old/1/old-1.jar".into(),
            "libs/natives/gone".into(),
            "runtime/java-runtime-orphan".into(),
        ]
    );
    // A preview changes nothing
    assert!(tree.has(&jar("orphan")) && tree.has("runtime/java-runtime-orphan"));

    let report = clean(&tree.instances, &tree.dirs, &options(true)).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    for gone in [
        "versions/other",
        "libs/g/two",
        "libs/g/orphan",
        "libs/natives/other",
        "runtime/java-runtime-other",
        "assets/indexes/other.json",
        "assets/objects/bb/bb00000000000000000000000000000000000002",
    ] {
        assert!(!tree.has(gone), "{gone}");
    }
    for kept in [
        "versions/used/used.json",
        "versions/used/used.jar",
        "versions/modloaders/fabric/used/1.json",
        "libs/modloaders/fabric/g/loader/1/loader-1.jar",
        "libs/authlib-injector.jar",
        "libs/natives/used/a.so",
        "assets/indexes/used.json",
        "assets/objects/aa/aa00000000000000000000000000000000000001",
        "assets/objects/cc/notes.txt",
        "runtime/java-runtime-used/bin/java",
        "runtime/my-jdk/bin/java",
        "instances/fun/saves/world/level.dat",
        &jar("one"),
    ] {
        assert!(tree.has(kept), "{kept}");
    }
}

#[test]
fn what_cannot_be_read_is_not_guessed() {
    use CleanCategory::{Assets, Java, Libraries, Natives, Versions};
    let tree = Tree::new("clean_broken");
    let _home = HomeGuard::new(&tree.tmp.join("home"));

    tree.write("versions/bad/bad.json", "{");
    let refused = tree.refused();
    for category in [Versions, Libraries, Natives, Assets, Java] {
        assert!(refused.contains(&category), "{category}");
    }
    assert_eq!(tree.planned(true), Vec::<String>::new());
    fs::remove_dir_all(tree.tmp.join("versions/bad")).unwrap();

    tree.write("instances/broken/rml.json", "{");
    assert!(tree.refused().contains(&Libraries));
    assert_eq!(tree.planned(true), Vec::<String>::new());
    fs::remove_dir_all(tree.tmp.join("instances/broken")).unwrap();

    fs::remove_file(tree.tmp.join("assets/indexes/used.json")).unwrap();
    assert_eq!(tree.refused(), [Assets]);

    // A wrong versions directory makes nothing look unused
    let mut dirs = tree.dirs.clone();
    dirs.versions = tree.tmp.join("elsewhere");
    let plan = plan_cleanup(&tree.instances, &dirs, &options(true)).unwrap();
    assert!(plan.items.is_empty(), "{:?}", plan.items);
}

#[test]
fn directories_that_hold_other_things_are_refused() {
    let tree = Tree::new("clean_roots");
    let home = tree.tmp.join("home");
    let _home = HomeGuard::new(&home);
    for libs in [
        tree.tmp.path().to_path_buf(),
        tree.tmp.join("instances"),
        tree.tmp.join("versions"),
        home.clone(),
        home.join(".minecraft/libraries"),
    ] {
        fs::create_dir_all(&libs).unwrap();
        write_file(&libs.join("g/x/1/x-1.jar"), b"x");
        let mut dirs = tree.dirs.clone();
        dirs.libs = libs.canonicalize().unwrap();
        let plan = plan_cleanup(&tree.instances, &dirs, &options(true)).unwrap();
        assert!(
            plan.refused.iter().any(|r| r.0 == CleanCategory::Libraries),
            "{}",
            libs.display()
        );
        assert!(
            !plan
                .items
                .iter()
                .any(|i| i.category == CleanCategory::Libraries),
            "{}",
            libs.display()
        );
    }
}

#[cfg(unix)]
#[test]
fn links_are_not_followed() {
    use std::os::unix::fs::symlink;
    let tree = Tree::new("clean_links");
    let _home = HomeGuard::new(&tree.tmp.join("home"));
    tree.write("outside/o/1/o-1.jar", "out");
    tree.write("outside/bin/java", "out");
    tree.write("outside/.version", "1");
    symlink(tree.tmp.join("outside"), tree.tmp.join("libs/linked")).unwrap();
    symlink(tree.tmp.join("outside"), tree.tmp.join("runtime/linked")).unwrap();
    symlink(
        tree.tmp.join("outside"),
        tree.tmp.join("libs/natives/linked"),
    )
    .unwrap();
    let report = clean(&tree.instances, &tree.dirs, &options(true)).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert!(tree.has("outside/o/1/o-1.jar") && tree.has("outside/bin/java"));
    assert!(tree.tmp.join("libs/linked").is_symlink());
}

#[test]
fn an_installation_in_progress_blocks_cleaning() {
    let tree = Tree::new("clean_busy");
    let _home = HomeGuard::new(&tree.tmp.join("home"));
    // What every installer holds
    let lock = fs::File::create(tree.tmp.join("libs/.rml-lock")).unwrap();
    lock.lock_shared().unwrap();
    let error = clean(&tree.instances, &tree.dirs, &options(false)).unwrap_err();
    assert!(error.to_string().contains("in use"), "{error}");
    assert!(tree.has(&jar("orphan")));
    drop(lock);
    clean(&tree.instances, &tree.dirs, &options(false)).unwrap();
    assert!(!tree.has(&jar("orphan")));
    assert!(Path::new(&tree.dirs.libs).is_dir());
}

/// A file that looks as if it was abandoned long ago.
fn age(path: &Path) {
    let then = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(then).unwrap();
}

#[test]
fn files_of_the_user_stay_in_the_shared_directories() {
    let tree = Tree::new("clean_users");
    let _home = HomeGuard::new(&tree.tmp.join("home"));
    let profile = r#"{"libraries":[]}"#;
    let kept = [
        "libs/mine/x.jar",
        "libs/a/b/c/other.jar",
        "libs/g/x/1/x-2.jar",
        "libs/g/x/1/x-1sources.jar",
        "libs/modloaders/fabric/mine/x.jar",
        "libs/natives/mine/notes.txt",
        "libs/natives/mine/a.so",
        "assets/objects/dddd/dddd000000000000000000000000000000000004",
        "assets/indexes/mine.json",
        "runtime/my-runtime/.version",
        "runtime/my-runtime/bin/java",
        "runtime/java-runtime-empty/.version",
        // A patched client cannot be downloaded again
        "versions/patched/patched.jar",
        "versions/modloaders/fabric/absent/1.json",
        "versions/modloaders/neoforge/.tmpmine1/notes.txt",
        "libs/mine/.notes.tmp-1-2",
        "assets/.notes.part-1-2",
    ];
    for path in kept {
        tree.write(path, profile);
    }
    let patched = serde_json::json!({
        "id": "patched", "libraries": [],
        "downloads": {"client": {"url": "http://127.0.0.1:9/c.jar", "sha1": "00"}},
    });
    tree.write("versions/patched/patched.json", &patched.to_string());
    // Empty before anything was cleaned
    for dir in ["libs/empty", "libs/natives/empty", "assets/objects/ee"] {
        fs::create_dir_all(tree.tmp.join(dir)).unwrap();
    }
    // What the launcher left unfinished still goes
    let unfinished = [
        "libs/g/one/1/.one-1.jar.part-1-2",
        "assets/indexes/.used.json.tmp-1-2",
    ];
    for path in unfinished {
        tree.write(path, "part");
    }
    for path in kept.iter().chain(&unfinished) {
        age(&tree.tmp.join(path));
    }

    let report = clean(&tree.instances, &tree.dirs, &options(true)).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    for path in kept {
        assert!(tree.has(path), "{path}");
    }
    for dir in ["libs/empty", "libs/natives/empty", "assets/objects/ee"] {
        assert!(tree.has(dir), "{dir}");
    }
    for path in unfinished {
        assert!(!tree.has(path), "{path}");
    }
    assert!(!tree.has(&jar("orphan")) && !tree.has("libs/g/orphan"));
}

#[test]
fn directories_of_other_launchers_are_refused() {
    let tree = Tree::new("clean_foreign");
    let _home = HomeGuard::new(&tree.tmp.join("home"));
    let mut others = Vec::new();
    for (marker, dir) in [
        ("prism/prismlauncher.cfg", "prism/libraries"),
        ("multimc/multimc.cfg", "multimc/libraries"),
        ("vanilla/launcher_profiles.json", "vanilla/a/libraries"),
        ("store/libraries/launcher_accounts.json", "store/libraries"),
        ("x/.minecraft/readme", "x/.minecraft/libraries"),
    ] {
        tree.write(marker, "{}");
        tree.write(&format!("{dir}/g/x/1/x-1.jar"), "x");
        others.push(tree.tmp.join(dir));
    }
    #[cfg(unix)]
    {
        let link = tree.tmp.join("innocent");
        std::os::unix::fs::symlink(tree.tmp.join("prism/libraries"), &link).unwrap();
        others.push(link);
    }
    for libs in others {
        let mut dirs = tree.dirs.clone();
        dirs.libs = libs.clone();
        let report = clean(&tree.instances, &dirs, &options(true)).unwrap();
        for category in [CleanCategory::Libraries, CleanCategory::Natives] {
            assert!(
                report.refused.iter().any(|r| r.0 == category),
                "{}",
                libs.display()
            );
        }
        assert!(libs.join("g/x/1/x-1.jar").is_file(), "{}", libs.display());
    }
}
