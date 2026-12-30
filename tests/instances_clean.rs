#![cfg(feature = "instances")]

mod common;

use std::fs;
use std::path::Path;

use common::{HomeGuard, TempDir, write_file};
use rmlib::extra::instances::{
    CleanCategory, CleanDirs, CleanOptions, Instances, clean, plan_cleanup,
};
use rmlib::extra::profiles::InstanceConfig;

const USED: &str = "86f7e437faa5a7fce15d1ddcb9eaeaea377667b8";
const OTHER: &str = "e9d71f5ee7c92d6dc9e92ffdad17b8bd49418f98";
const ORPHAN: &str = "11f6ad8ec52a2984abaafd7c3b516503785c2072";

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
        tree.version("1.20.1", "one", USED, "java-runtime-used");
        tree.version("1.7.10", "two", OTHER, "java-runtime-other");
        for name in ["one", "two", "orphan"] {
            tree.write(&jar(name), name);
        }
        for id in ["1.20.1", "1.7.10", "1.12.2"] {
            tree.write(&format!("libs/natives/{id}/a.so"), "so");
        }
        tree.write("libs/authlib-injector.jar", "ely");
        tree.write(&format!("assets/objects/11/{ORPHAN}"), "x");
        tree.write("assets/objects/11/notes.txt", "mine");
        for java in [
            "java-runtime-used",
            "java-runtime-other",
            "java-runtime-orphan",
        ] {
            tree.write(&format!("runtime/{java}/.manifest.json"), "{}");
            tree.write(&format!("runtime/{java}/.version"), "1");
            tree.write(&format!("runtime/{java}/bin/java"), "java");
        }
        // Not installed by the launcher
        tree.write("runtime/my-jdk/bin/java", "java");
        tree.write(
            "versions/modloaders/fabric/1.20.1/1.json",
            r#"{"id":"fabric-loader-1-1.20.1","inheritsFrom":"1.20.1","mainClass":"Main","libraries":[{"name":"g:loader:1"}]}"#,
        );
        tree.write("libs/modloaders/fabric/g/loader/1/loader-1.jar", "l");
        tree.write("libs/modloaders/fabric/g/old/1/old-1.jar", "o");
        let config = InstanceConfig {
            version_id: Some("1.20.1".into()),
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
        let content = if object == USED { "a" } else { "b" };
        self.write(
            &format!("assets/objects/{}/{object}", &object[..2]),
            content,
        );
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
            format!("assets/objects/11/{ORPHAN}"),
            jar("orphan"),
            "libs/modloaders/fabric/g/old/1/old-1.jar".into(),
            "libs/natives/1.12.2".into(),
            "runtime/java-runtime-orphan".into(),
        ]
    );
    // A preview changes nothing
    assert!(tree.has(&jar("orphan")) && tree.has("runtime/java-runtime-orphan"));

    let report = clean(&tree.instances, &tree.dirs, &options(true)).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    for gone in [
        "versions/1.7.10",
        "libs/g/two",
        "libs/g/orphan",
        "libs/natives/1.7.10",
        "runtime/java-runtime-other",
        "assets/indexes/1.7.10.json",
        &format!("assets/objects/e9/{OTHER}"),
    ] {
        assert!(!tree.has(gone), "{gone}");
    }
    for kept in [
        "versions/1.20.1/1.20.1.json",
        "versions/1.20.1/1.20.1.jar",
        "versions/modloaders/fabric/1.20.1/1.json",
        "libs/modloaders/fabric/g/loader/1/loader-1.jar",
        "libs/authlib-injector.jar",
        "libs/natives/1.20.1/a.so",
        "assets/indexes/1.20.1.json",
        &format!("assets/objects/86/{USED}"),
        "assets/objects/11/notes.txt",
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

    fs::remove_file(tree.tmp.join("assets/indexes/1.20.1.json")).unwrap();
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

#[test]
fn plausible_names_are_not_proof() {
    let tree = Tree::new("clean_names");
    let _home = HomeGuard::new(&tree.tmp.join("home"));
    let index = r#"{"objects":{}}"#;
    let kept = [
        "libs/natives/mine-natives/n2.dll",
        "libs/natives/1.20-mine/n.so",
        "libs/natives/2.0/n.so",
        "assets/objects/dd/dd00000000000000000000000000000000000009",
        "assets/indexes/mine.json",
        // Named like a Mojang runtime, without its list of files
        "runtime/java-runtime-mine/.version",
        "runtime/java-runtime-mine/bin/java",
        "versions/modloaders/fabric/1.8.9/mine.json",
        "versions/my-pack/my-pack.json",
        "versions/my-pack/my-pack.jar",
    ];
    for path in kept {
        tree.write(path, index);
    }
    let profile = r#"{"id":"fabric-loader-1-1.8.9","inheritsFrom":"1.8.9",
        "mainClass":"Main","libraries":[]}"#;
    tree.write("versions/modloaders/fabric/1.8.9/mine.json", profile);
    let pack = serde_json::json!({
        "id": "my-pack", "libraries": [],
        "downloads": {"client": {"url": "http://127.0.0.1:9/c.jar",
            "sha1": "d2a04d71301a8915217dd5faf81d12cffd6cd958"}},
    });
    tree.write("versions/my-pack/my-pack.json", &pack.to_string());
    tree.write("versions/my-pack/my-pack.jar", "client");
    let versions = [
        "1.21",
        "24w14a",
        "1.21-rc1",
        "b1.7.3",
        "a1.2.3_04",
        "26.1-snapshot-2",
    ];
    for id in versions {
        tree.write(&format!("libs/natives/{id}/a.so"), "so");
    }
    let report = clean(&tree.instances, &tree.dirs, &options(true)).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    for path in kept {
        assert!(tree.has(path), "{path}");
    }
    for id in versions {
        assert!(!tree.has(&format!("libs/natives/{id}")), "{id}");
    }
}

#[test]
fn versions_that_are_left_alone_keep_what_they_need() {
    let tree = Tree::new("clean_kept");
    let _home = HomeGuard::new(&tree.tmp.join("home"));
    tree.write("versions/launcher_profiles.json", "{}");
    let report = clean(&tree.instances, &tree.dirs, &options(true)).unwrap();
    assert!(
        report
            .refused
            .iter()
            .any(|r| r.0 == CleanCategory::Versions)
    );
    for path in [
        &jar("two"),
        "libs/natives/1.7.10/a.so",
        "assets/indexes/1.7.10.json",
        "runtime/java-runtime-other/bin/java",
        &format!("assets/objects/e9/{OTHER}"),
    ] {
        assert!(tree.has(path), "{path}");
    }
}

#[test]
fn configured_instances_keep_their_files_when_another_directory_is_cleaned_for() {
    let tree = Tree::new("clean_configured");
    let _home = HomeGuard::new(&tree.tmp.join("home"));
    assert!(tree.planned(true).contains(&jar("two")));

    let configured = Instances::at(tree.tmp.join("home/rml/instances"));
    let config = InstanceConfig {
        version_id: Some("1.7.10".into()),
        ..Default::default()
    };
    configured.create("mine", &config).unwrap();
    assert!(!tree.planned(true).contains(&jar("two")));
}

#[test]
fn forge_and_what_it_finds_by_itself_are_known() {
    let tree = Tree::new("clean_forge");
    let _home = HomeGuard::new(&tree.tmp.join("home"));
    let versions = [
        ("1.20.1", "1", "1.20.1-forge-1"),
        ("1.20.1", "2", "1.20.1-forge-2"),
        ("1.7.10", "3", "1.7.10-Forge3-1.7.10"),
    ];
    for (minecraft, release, id) in versions {
        let profile = serde_json::json!({
            "id": id, "inheritsFrom": minecraft, "mainClass": "Main",
            "libraries": [{"name": format!("g:loader:{release}")}],
            "files": [{"path": format!("g/client/{release}/client-{release}.jar")}],
        });
        tree.write(
            &format!("versions/modloaders/forge/{minecraft}/{release}.json"),
            &profile.to_string(),
        );
        for file in ["loader/{}/loader-{}.jar", "client/{}/client-{}.jar"] {
            let file = file.replace("{}", release);
            tree.write(&format!("libs/modloaders/forge/g/{file}"), "l");
        }
    }
    let config = InstanceConfig {
        version_id: Some("1.20.1".into()),
        forge: Some("1".into()),
        ..Default::default()
    };
    tree.instances.create("forge", &config).unwrap();
    assert!(!tree.planned(false).iter().any(|p| p.contains("forge")));
    // Only the installer needed this program
    let tool = "libs/modloaders/forge/g/tool/1/tool-1.jar";
    tree.write(tool, "l");
    assert!(tree.planned(false).contains(&tool.to_string()));
    clean(&tree.instances, &tree.dirs, &options(true)).unwrap();
    for (minecraft, release, _) in versions {
        let kept = release == "1";
        for path in [
            format!("versions/modloaders/forge/{minecraft}/{release}.json"),
            format!("libs/modloaders/forge/g/loader/{release}/loader-{release}.jar"),
            format!("libs/modloaders/forge/g/client/{release}/client-{release}.jar"),
        ] {
            assert_eq!(tree.has(&path), kept, "{path}");
        }
    }
}

#[test]
fn quilt_profiles_and_libraries_are_known() {
    let tree = Tree::new("clean_quilt");
    let _home = HomeGuard::new(&tree.tmp.join("home"));
    for release in ["1", "2"] {
        let profile = serde_json::json!({
            "id": format!("quilt-loader-{release}-1.20.1"), "inheritsFrom": "1.20.1",
            "mainClass": "Main", "libraries": [{"name": format!("g:loader:{release}")}],
        });
        tree.write(
            &format!("versions/modloaders/quilt/1.20.1/{release}.json"),
            &profile.to_string(),
        );
        tree.write(
            &format!("libs/modloaders/quilt/g/loader/{release}/loader-{release}.jar"),
            "l",
        );
    }
    let config = InstanceConfig {
        version_id: Some("1.20.1".into()),
        quilt: Some("1".into()),
        ..Default::default()
    };
    tree.instances.create("quilt", &config).unwrap();
    assert!(!tree.planned(false).iter().any(|p| p.contains("quilt")));
    clean(&tree.instances, &tree.dirs, &options(true)).unwrap();
    for (release, kept) in [("1", true), ("2", false)] {
        for path in [
            format!("versions/modloaders/quilt/1.20.1/{release}.json"),
            format!("libs/modloaders/quilt/g/loader/{release}/loader-{release}.jar"),
        ] {
            assert_eq!(tree.has(&path), kept, "{path}");
        }
    }
}
