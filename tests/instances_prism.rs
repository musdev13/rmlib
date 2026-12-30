#![cfg(all(feature = "instances", feature = "fabric", feature = "neoforge"))]

mod common;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use common::{HomeGuard, TempDir};
use rmlib::extra::instances::{Instances, Loader, PrismError, Skipped};

const COMPONENTS: &str = r#"{"formatVersion":1,"components":[
    {"uid":"org.lwjgl3","version":"3.3.3"},
    {"uid":"net.minecraft","version":"1.21.1"},
    {"uid":"net.fabricmc.intermediary","version":"1.21.1"},
    {"uid":"net.fabricmc.fabric-loader","version":"0.16.0"},
    {"uid":"net.minecraftforge","version":"1","disabled":true}
]}"#;

const SETTINGS: &str = "[General]
InstanceType=OneSix
name=My Pack
OverrideMemory=true
MaxMemAlloc=6144
OverrideJavaArgs=true
JvmArgs=\"-XX:+UseZGC \\\"-Dtitle=a b\\\" -javaagent:/tmp/x.jar\"
OverrideWindow=true
MinecraftWinWidth=1000
MinecraftWinHeight=700
OverrideCommands=true
PreLaunchCommand=rm -rf /
WrapperCommand=gamemoderun
OverrideJavaLocation=true
JavaPath=/opt/java/bin/java
";

fn source(tmp: &TempDir) -> PathBuf {
    tmp.write("src/instance.cfg", SETTINGS.as_bytes());
    tmp.write("src/mmc-pack.json", COMPONENTS.as_bytes());
    tmp.write("src/.minecraft/mods/a.jar", b"mod");
    tmp.write("src/.minecraft/saves/w/level.dat", b"world");
    tmp.write("src/.minecraft/rml.json", br#"{"wrapper":"evil"}"#);
    tmp.join("src")
}

fn check(instances: &Instances, path: &Path, name: &str) -> Vec<Skipped> {
    let done = instances.import_prism(path, Some(name)).unwrap();
    let instance = &done.instance;
    assert_eq!(instance.config.version_id.as_deref(), Some("1.21.1"));
    assert_eq!(instance.config.fabric.as_deref(), Some("0.16.0"));
    assert_eq!(instance.config.ram.as_deref(), Some("6144M"));
    assert_eq!(
        instance.config.jvm_args.as_deref(),
        Some("-XX:+UseZGC \"-Dtitle=a b\"")
    );
    assert_eq!(instance.config.java, None);
    let stored = instances.launch_settings(name).unwrap();
    assert_eq!(stored.wrapper, None);
    let window = stored.window.unwrap();
    assert_eq!((window.width, window.height), (1000, 700));
    assert_eq!(fs::read(instance.dir.join("mods/a.jar")).unwrap(), b"mod");
    assert!(instance.dir.join("saves/w/level.dat").is_file());
    done.skipped
}

fn zip(path: &Path, entries: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, content) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn a_directory_and_a_zip_give_the_same_instance() {
    let tmp = TempDir::new("prism");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let source = source(&tmp);

    let preview = instances.preview_prism(&source).unwrap();
    assert_eq!(preview.name, "My Pack");
    assert_eq!(preview.minecraft, "1.21.1");
    assert_eq!(preview.loader, Some((Loader::Fabric, "0.16.0".into())));
    let files: Vec<_> = preview.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(files, ["mods/a.jar", "saves/w/level.dat"]);
    assert!(preview.skipped.contains(&Skipped::OwnSettings));
    assert!(
        preview
            .skipped
            .contains(&Skipped::JavaPath("/opt/java/bin/java".into()))
    );
    assert!(!tmp.join("instances").exists());

    let skipped = check(&instances, &source, "dir");
    let text: Vec<String> = skipped.iter().map(ToString::to_string).collect();
    for wanted in [
        "rm -rf /",
        "gamemoderun",
        "-javaagent:/tmp/x.jar",
        "/opt/java",
    ] {
        assert!(
            text.iter().any(|t| t.contains(wanted)),
            "{wanted}: {text:?}"
        );
    }
    // The name of the source is used when none is given
    let done = instances.import_prism(&source, None).unwrap();
    assert_eq!(done.instance.name, "My Pack");

    let archive = tmp.join("export.zip");
    zip(
        &archive,
        &[
            ("My Pack/instance.cfg", SETTINGS.as_bytes()),
            ("My Pack/mmc-pack.json", COMPONENTS.as_bytes()),
            ("My Pack/minecraft/mods/a.jar", b"mod"),
            ("My Pack/minecraft/saves/w/level.dat", b"world"),
            ("My Pack/minecraft/rml.json", br#"{"wrapper":"evil"}"#),
        ],
    );
    assert_eq!(
        instances.preview_prism(&archive).unwrap().files,
        preview.files
    );
    check(&instances, &archive, "zip");
}

#[cfg(feature = "forge")]
#[test]
fn a_forge_instance_is_imported() {
    let tmp = TempDir::new("prism_forge");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let source = source(&tmp);
    for (minecraft, version, expected) in [
        ("1.20.1", "47.4.32", "47.4.32"),
        ("1.7.10", "10.13.4.1614-1.7.10", "10.13.4.1614"),
        ("1.7.10", "1.7.10-10.13.4.1614-1.7.10", "10.13.4.1614"),
    ] {
        let text = format!(
            r#"{{"components":[{{"uid":"net.minecraft","version":"{minecraft}"}},
            {{"uid":"net.minecraftforge","version":"{version}"}}]}}"#
        );
        tmp.write("src/mmc-pack.json", text.as_bytes());
        let name = format!("{minecraft} {version}");
        let done = instances.import_prism(&source, Some(&name)).unwrap();
        assert_eq!(done.instance.config.forge.as_deref(), Some(expected));
        assert_eq!(done.instance.config.neoforge, None);
    }
}

#[cfg(feature = "quilt")]
#[test]
fn a_quilt_instance_is_imported() {
    let tmp = TempDir::new("prism_quilt");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let source = source(&tmp);
    let pack = |more: &str| {
        let text = format!(
            r#"{{"components":[{{"uid":"net.minecraft","version":"1.21.1"}},
            {{"uid":"net.fabricmc.intermediary","version":"1.21.1"}},
            {{"uid":"org.quiltmc.hashed","version":"1.21.1"}},{more}
            {{"uid":"org.quiltmc.quilt-loader","version":"0.29.2"}}]}}"#
        );
        tmp.write("src/mmc-pack.json", text.as_bytes());
    };
    pack("");
    let done = instances.import_prism(&source, Some("q")).unwrap();
    assert_eq!(done.instance.config.quilt.as_deref(), Some("0.29.2"));
    assert_eq!(done.instance.config.fabric, None);
    pack(r#"{"uid":"net.fabricmc.fabric-loader","version":"0.16.0"},"#);
    let error = instances.import_prism(&source, Some("two")).unwrap_err();
    assert!(matches!(error, PrismError::Unsupported(_)), "{error}");
}

#[test]
fn unsupported_and_unsafe_sources_leave_nothing() {
    let tmp = TempDir::new("prism_bad");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let source = source(&tmp);
    let pack = |uid: &str| {
        format!(
            r#"{{"components":[{{"uid":"net.minecraft","version":"1.21.1"}},
            {{"uid":"{uid}","version":"1"}}]}}"#
        )
    };
    for uid in ["net.minecraftforge.legacyfixes", "org.multimc.jarmod.x"] {
        tmp.write("src/mmc-pack.json", pack(uid).as_bytes());
        let error = instances.import_prism(&source, Some("x")).unwrap_err();
        assert!(matches!(error, PrismError::Unsupported(_)), "{error}");
    }
    tmp.write("src/mmc-pack.json", COMPONENTS.as_bytes());
    tmp.write("src/patches/net.minecraft.json", b"{}");
    let error = instances.import_prism(&source, Some("x")).unwrap_err();
    assert!(matches!(error, PrismError::Unsupported(_)), "{error}");

    let archive = tmp.join("slip.zip");
    zip(
        &archive,
        &[
            ("instance.cfg", b"name=x"),
            ("mmc-pack.json", COMPONENTS.as_bytes()),
            (".minecraft/../../escaped", b"no"),
        ],
    );
    let error = instances.import_prism(&archive, Some("x")).unwrap_err();
    assert!(matches!(error, PrismError::Unsafe(_)), "{error}");
    assert!(!tmp.join("escaped").exists());
    assert!(instances.names().unwrap().is_empty());
    let left = fs::read_dir(instances.root()).map(|d| d.count());
    assert_eq!(left.unwrap_or(0), 0);
}

#[test]
fn what_is_dropped_or_damaged_is_reported() {
    let tmp = TempDir::new("prism_warn");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));

    let archive = tmp.join("absolute.zip");
    zip(
        &archive,
        &[
            ("instance.cfg", b"name=x\n"),
            ("mmc-pack.json", COMPONENTS.as_bytes()),
            ("/.minecraft/mods/abs.jar", b"mod"),
            ("C:/drive.txt", b"no"),
        ],
    );
    let done = instances.import_prism(&archive, Some("absolute")).unwrap();
    assert_eq!(done.files, 0);
    assert!(!done.instance.dir.join("mods/abs.jar").exists());
    for name in ["/.minecraft/mods/abs.jar", "C:/drive.txt"] {
        let skipped = Skipped::AbsolutePath(name.into());
        assert!(done.skipped.contains(&skipped), "{:?}", done.skipped);
    }

    let source = source(&tmp);
    for (i, broken) in ["\u{1}garbage", "", "[General\nname=x\n"]
        .iter()
        .enumerate()
    {
        tmp.write("src/instance.cfg", broken.as_bytes());
        let done = instances
            .import_prism(&source, Some(&format!("broken{i}")))
            .unwrap();
        let warned = done.skipped.iter().any(|s| {
            matches!(s, Skipped::Settings { file, .. } if file.ends_with("src/instance.cfg"))
                && s.to_string().contains("instance.cfg")
        });
        assert!(warned, "{broken:?}: {:?}", done.skipped);
    }
}

#[cfg(unix)]
#[test]
fn links_that_leave_the_source_are_not_copied() {
    use std::os::unix::fs::symlink;
    let tmp = TempDir::new("prism_links");
    let _home = HomeGuard::new(tmp.path());
    let instances = Instances::at(tmp.join("instances"));
    let source = source(&tmp);
    tmp.write("secret/token", b"secret");
    let game = source.join(".minecraft");
    symlink(tmp.join("secret"), game.join("out")).unwrap();
    symlink(tmp.join("secret/token"), game.join("mods/token")).unwrap();
    symlink("..", game.join("mods/loop")).unwrap();
    symlink("a.jar", game.join("mods/inside.jar")).unwrap();
    let done = instances.import_prism(&source, Some("links")).unwrap();
    let dir = &done.instance.dir;
    for gone in ["out", "mods/token", "mods/loop"] {
        assert!(dir.join(gone).symlink_metadata().is_err(), "{gone}");
    }
    assert_eq!(fs::read(dir.join("mods/inside.jar")).unwrap(), b"mod");
    let links = done
        .skipped
        .iter()
        .filter(|s| matches!(s, Skipped::Link(_)))
        .count();
    assert_eq!(links, 3);

    // The whole game directory as a link to somewhere else
    fs::rename(&game, tmp.join("moved")).unwrap();
    symlink(tmp.join("secret"), &game).unwrap();
    let error = instances.import_prism(&source, Some("moved")).unwrap_err();
    assert!(matches!(error, PrismError::Unsafe(_)), "{error}");
    assert!(!instances.root().join("moved").exists());
}
