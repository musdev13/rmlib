#![cfg(all(feature = "server", feature = "modrinth", feature = "resman-plugins"))]

#[path = "common/catalog.rs"]
mod catalog;
mod common;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use catalog::{Catalog, serve};
use common::{HomeGuard, TempDir, write_file};
use rmlib::extra::instances::{Problem, UpgradeError, UpgradeKind, UpgradePlan};
use rmlib::extra::modrinth::{VersionType, hash};
use rmlib::extra::resman::plugins::{self, info_from_file, scan_dir};
use rmlib::extra::server::{
    CoreChoice, Properties, ServerConfig, ServerCore, ServerError, Servers,
};
use serde_json::{Value, json};

fn zip_of(path: &Path, files: &[(&str, &str)]) {
    let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, text) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

const ESSENTIALS: &str = r#"# Essentials
name: Essentials
version: '2.20.1'   # released
main: com.earth2me.essentials.Essentials
authors: [Zenexer, "ementalo, jr", 'KHobbits']
author: md_5
website: https://essentialsx.net/#download
description: Provides an essential, core set of commands
  for Bukkit.
api-version: "1.13"
softdepend:
- Vault   # economy
- LuckPerms
depend: []
commands:
  home:
    description: Not the one of the plugin
    aliases: [h]
"#;

const PAPER: &str = r#"name: Modern
version: 1.0.0
main: a.b.C
api-version: '1.21'
folia-supported: true
description: |
  First line.
  Second line.
authors:
  - one
  - two
dependencies:
  bootstrap:
    Early:
      required: true
  server:
    Vault:
      load: BEFORE
    PlaceholderAPI:
      required: false
      join-classpath: true
"#;

#[test]
fn plugin_descriptions_are_read_and_toggled() {
    let tmp = TempDir::new("plugins");
    let dir = tmp.join("plugins");
    fs::create_dir(&dir).unwrap();
    zip_of(&dir.join("a.jar"), &[("plugin.yml", ESSENTIALS)]);
    zip_of(&dir.join("b.jar"), &[("paper-plugin.yml", PAPER)]);
    write_file(&dir.join("c.jar.disabled"), b"not a zip");
    write_file(&dir.join("config.yml"), b"x");
    let found = scan_dir(&dir).unwrap();
    assert_eq!(found.len(), 3);
    let a = &found[0];
    assert_eq!(a.name, "Essentials");
    assert_eq!(a.version.as_deref(), Some("2.20.1"));
    assert_eq!(a.authors, ["md_5", "Zenexer", "ementalo, jr", "KHobbits"]);
    assert_eq!(
        a.website.as_deref(),
        Some("https://essentialsx.net/#download")
    );
    assert_eq!(
        a.description.as_deref(),
        Some("Provides an essential, core set of commands for Bukkit.")
    );
    assert_eq!(a.api_version.as_deref(), Some("1.13"));
    assert_eq!(a.soft_depend, ["Vault", "LuckPerms"]);
    assert!(a.depend.is_empty() && !a.folia_supported && a.enabled);
    let b = &found[1];
    assert!(b.folia_supported);
    assert_eq!(b.description.as_deref(), Some("First line.\nSecond line."));
    assert_eq!(b.authors, ["one", "two"]);
    assert_eq!(b.depend, ["Vault"]);
    assert_eq!(b.soft_depend, ["PlaceholderAPI"]);
    let c = &found[2];
    assert_eq!((c.name.as_str(), c.enabled), ("c", false));

    let off = plugins::disable(&a.path).unwrap();
    assert!(!info_from_file(&off).unwrap().enabled);
    assert!(plugins::toggle(&off).unwrap().1);
}

struct Fixture {
    servers: Servers,
    plugins: PathBuf,
    server: PathBuf,
    catalog: Arc<Mutex<Catalog>>,
    _home: HomeGuard,
    tmp: TempDir,
}

/// `a` requires `lib` from its new version on. `c` is only for clients.
fn fixture(name: &str) -> Fixture {
    let tmp = TempDir::new(name);
    let home = HomeGuard::new(tmp.path());
    let mut catalog = Catalog::default();
    let needs = |id: &str| json!([{"project_id": id, "dependency_type": "required"}]);
    catalog.version("a1", "A", 1, "a-1.jar", json!([]));
    catalog.version("a2", "A", 2, "a-2.jar", needs("L"));
    catalog.version("l1", "L", 1, "lib.jar", json!([]));
    catalog.version("c1", "C", 1, "c.jar", json!([]));
    catalog.version("d1", "D", 1, "d.jar", needs("C"));
    for version in &mut catalog.versions {
        version["loaders"] = json!(["paper", "spigot"]);
    }
    catalog.client_only.insert("C".into());
    catalog.latest.insert("a1".into(), "a2".into());
    let catalog = Arc::new(Mutex::new(catalog));
    // SAFETY: every test holds the environment lock of `HomeGuard`
    unsafe { std::env::set_var("RML_MODRINTH_API", serve(Arc::clone(&catalog))) };

    let servers = Servers::at(tmp.join("servers"));
    let server = servers
        .create_with_core(
            "srv",
            &ServerConfig::new("1.21.1"),
            &Properties::new_server(),
            &CoreChoice::new(ServerCore::Paper, None),
        )
        .unwrap()
        .dir;
    Fixture {
        servers,
        plugins: server.join("plugins"),
        server,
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

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

impl Fixture {
    fn install(&self, project: &str) -> Result<UpgradePlan, ServerError> {
        let ids = [project.to_string()];
        block_on(
            self.servers
                .plan_content_install("srv", &ids, VersionType::Release),
        )
    }

    fn upgrade(&self) -> UpgradePlan {
        block_on(
            self.servers
                .plan_content_upgrade("srv", &[], VersionType::Release),
        )
        .unwrap()
    }

    fn apply(&self, plan: &UpgradePlan) -> Result<Option<PathBuf>, ServerError> {
        block_on(self.servers.apply_content(plan, false, |_| {})).map(|r| r.replaced)
    }

    fn old_a(&self) {
        write_file(&self.plugins.join("a-1.jar"), b"a-1.jar");
        write_file(&self.plugins.join("A/config.yml"), b"kept");
    }
}

#[test]
fn a_plugin_is_installed_with_its_dependency_and_upgraded() {
    let f = fixture("content_ok");
    let plan = f.install("A").unwrap();
    assert_eq!(plan.kind, UpgradeKind::Plugins);
    assert_eq!(plan.added.len(), 2);
    assert_eq!(f.apply(&plan).unwrap(), None);
    assert_eq!(names(&f.plugins), ["a-2.jar", "lib.jar"]);

    fs::remove_file(f.plugins.join("a-2.jar")).unwrap();
    f.old_a();
    let plan = f.upgrade();
    assert_eq!(plan.upgrades.len(), 1);
    let replaced = f.apply(&plan).unwrap().unwrap();
    assert_eq!(replaced, f.server.join("rml-host/replaced"));
    assert_eq!(names(&replaced), ["a-1.jar"]);
    assert_eq!(names(&f.plugins), ["A", "a-2.jar", "lib.jar"]);
    assert_eq!(fs::read(f.plugins.join("A/config.yml")).unwrap(), b"kept");
    assert!(!f.server.join("rml-host/content.json").exists());
}

#[test]
fn what_is_only_for_clients_is_refused() {
    let f = fixture("content_client");
    match f.install("C") {
        Err(ServerError::Content(e)) => {
            assert!(matches!(*e, UpgradeError::ClientOnly { .. }))
        }
        other => panic!("{other:?}"),
    }
    let plan = f.install("D").unwrap();
    assert!(matches!(
        plan.problems[..],
        [Problem::ClientOnlyDependency { .. }]
    ));
    assert!(f.apply(&plan).is_err());
    assert!(!f.plugins.exists());
}

#[test]
fn a_failed_or_killed_change_is_undone() {
    let f = fixture("content_rollback");
    f.old_a();
    // Downloads fine, but no file system takes such a name
    let long = format!("{}.jar", "x".repeat(300));
    {
        let mut catalog = f.catalog.lock().unwrap();
        catalog.files.insert("/files/long".into(), "lib.jar".into());
        let mut file = catalog.versions[2]["files"].clone();
        file[0]["filename"] = Value::String(long);
        catalog.set("l1", "files", file);
    }
    let plan = f.upgrade();
    assert_eq!((plan.upgrades.len(), plan.added.len()), (1, 1));
    match f.apply(&plan) {
        Err(ServerError::Content(e)) => assert!(matches!(*e, UpgradeError::RolledBack(_))),
        other => panic!("{other:?}"),
    }
    assert_eq!(names(&f.plugins), ["A", "a-1.jar"]);
    assert!(!f.server.join("rml-host/content.json").exists());

    // As killed after the new file was put in
    let pending = f.server.join("rml-host/replaced.new");
    fs::create_dir_all(&pending).unwrap();
    fs::rename(f.plugins.join("a-1.jar"), pending.join("a-1.jar")).unwrap();
    write_file(&f.plugins.join("a-2.jar"), b"a-2.jar");
    let journal = json!({"dir": "plugins", "old": ["a-1.jar"],
        "new": [["a-2.jar", hash::sha1_bytes(b"a-2.jar")]]});
    write_file(
        &f.server.join("rml-host/content.json"),
        journal.to_string().as_bytes(),
    );
    assert!(f.servers.recover_content("srv").unwrap());
    assert_eq!(names(&f.plugins), ["A", "a-1.jar"]);
    assert!(!f.servers.recover_content("srv").unwrap());
}

#[test]
fn vanilla_and_running_servers_are_refused() {
    let f = fixture("content_refused");
    let plan = f.install("L").unwrap();
    fs::create_dir_all(f.server.join("rml-host")).unwrap();
    let lock = fs::File::create(f.server.join("rml-host/lock")).unwrap();
    lock.try_lock().unwrap();
    assert!(matches!(
        f.apply(&plan),
        Err(ServerError::AlreadyRunning(_))
    ));
    assert!(!f.plugins.exists());
    drop(lock);

    f.servers
        .create(
            "plain",
            &ServerConfig::new("1.21.1"),
            &Properties::new_server(),
        )
        .unwrap();
    let ids = ["A".to_string()];
    let plan = f
        .servers
        .plan_content_install("plain", &ids, VersionType::Release);
    assert!(matches!(block_on(plan), Err(ServerError::NoContent(_))));
}

#[test]
fn a_pack_becomes_a_server_with_the_files_for_servers() {
    let f = fixture("content_pack");
    let base = std::env::var("RML_MODRINTH_API").unwrap();
    let file = |path: &str, jar: &str, server: &str| {
        json!({"path": path, "downloads": [format!("{base}/files/{jar}")],
            "hashes": {"sha1": hash::sha1_bytes(jar.as_bytes()),
                "sha512": hash::sha512_bytes(jar.as_bytes())},
            "env": {"client": "required", "server": server}})
    };
    let index = json!({
        "formatVersion": 1, "game": "minecraft", "name": "Pack", "versionId": "1",
        "dependencies": {"minecraft": "1.21.1", "fabric-loader": "0.16.0"},
        "files": [file("mods/a.jar", "a-1.jar", "required"),
            file("mods/c.jar", "c.jar", "unsupported")],
    })
    .to_string();
    let pack = f.tmp.join("pack.mrpack");
    zip_of(
        &pack,
        &[
            ("modrinth.index.json", &index),
            ("overrides/config/x", "common"),
            (
                "overrides/server.properties",
                "motd=hi\nserver-port=1\nenable-rcon=true\nrcon.password=known\nlevel-name=../../x\n",
            ),
            ("server-overrides/config/x", "server"),
            ("client-overrides/options.txt", "client"),
            ("overrides/ops.json", "[]"),
        ],
    );
    let done = block_on(f.servers.import_mrpack(&pack, None, |_, _| {})).unwrap();
    let dir = &done.server.dir;
    assert_eq!(done.server.name, "Pack");
    assert_eq!(names(&dir.join("mods")), ["a.jar"]);
    assert_eq!(fs::read(dir.join("config/x")).unwrap(), b"server");
    assert!(!dir.join("options.txt").exists() && !done.server.eula_accepted().unwrap());
    let properties = done.server.properties().unwrap();
    assert_eq!(properties.get("motd"), Some("hi"));
    assert_eq!(properties.get("server-port"), Some("25565"));
    assert_eq!(properties.get("online-mode"), Some("true"));
    assert_eq!(properties.get("enable-rcon"), Some("false"));
    assert_eq!(properties.get("rcon.password"), None);
    assert_eq!(properties.get("level-name"), Some("world"));
    assert!(!dir.join("ops.json").exists());
    let core = done.server.core().unwrap();
    assert_eq!(core, CoreChoice::new(ServerCore::Fabric, Some("0.16.0")));

    for bad in ["overrides/eula.txt", "server-overrides/RML-HOST/lock"] {
        zip_of(&pack, &[("modrinth.index.json", &index), (bad, "x")]);
        let result = block_on(f.servers.import_mrpack(&pack, Some("bad"), |_, _| {}));
        assert!(result.is_err(), "{bad}");
    }
    assert_eq!(names(f.servers.root()), ["Pack", "srv"]);
}
