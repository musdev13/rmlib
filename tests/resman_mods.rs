#![cfg(feature = "resman-mods")]

mod common;

use std::fs;
use std::io::Write;
use std::path::Path;

use common::{HomeGuard, TempDir};
use rmlib::extra::resman::mods::{
    FallbackPolicy, Field, Format, ModError, ModLoader, Priority, Source, disable, enable,
    info_by_id, info_file_as, info_from_file, is_enabled, parse_fields, scan, scan_as, scan_dir,
    toggle,
};

fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let f = fs::File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions = Default::default();
    for (name, data) in entries {
        zip.start_file(*name, opts).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

fn fabric_jar(path: &Path, id: &str, name: &str) {
    let fmj = format!(
        r#"{{"schemaVersion":1,"id":"{id}","version":"1.0.0+mc1.21.1","name":"{name}","description":"desc {name}","authors":["Author {name}"],"license":"MIT","depends":{{"minecraft":"1.21.1","fabric-loader":">=0.15","fabric-api":"*","sodium":"0.8.x"}},"recommends":{{"modmenu":"*"}}}}"#
    );
    write_zip(path, &[("fabric.mod.json", fmj.as_bytes())]);
}

fn neoforge_jar(path: &Path, id: &str, name: &str) {
    let toml = format!(
        r#"modLoader = "javafml"
loaderVersion = "[1,)"
license = "MIT"
[[mods]]
modId = "{id}"
version = "1.21.1-1.0.0"
displayName = "{name}"
authors = "Author A, Author B"
description = '''desc {name}'''
[[dependencies.{id}]]
modId = "neoforge"
type = "required"
versionRange = "[1.0.0,)"
[[dependencies.{id}]]
modId = "minecraft"
type = "required"
versionRange = "[1.21.1,1.21.2)"
[[dependencies.{id}]]
modId = "commonnetworking"
type = "required"
versionRange = "[1.0.16,)"
[[dependencies.{id}]]
modId = "optional_lib"
type = "optional"
versionRange = "*"
"#
    );
    write_zip(path, &[("META-INF/neoforge.mods.toml", toml.as_bytes())]);
}

fn decoy_neoforge(path: &Path) {
    let decoy = r#"{"schemaVersion":1,"id":"x-wrongloader","version":"not a fabric mod","name":"X","description":"d","authors":[],"entrypoints":{"preLaunch":["x.FabricError"]}}"#;
    let toml = r#"modLoader = "javafml"
loaderVersion = "[1,)"
license = "All rights reserved"
[[mods]]
modId = "x"
version = "1.0.0"
displayName = "X"
description = "d"
"#;
    write_zip(
        path,
        &[
            ("fabric.mod.json", decoy.as_bytes()),
            ("META-INF/neoforge.mods.toml", toml.as_bytes()),
        ],
    );
}

#[test]
fn scan_finds_fabric_and_neoforge() {
    let home = TempDir::new("rm_scan");
    let _guard = HomeGuard::new(home.path());
    let game = home.join("game");
    fabric_jar(&game.join("mods").join("sodium.jar"), "sodium", "Sodium");
    neoforge_jar(&game.join("mods").join("jei.jar"), "jei", "JEI");

    let list = scan(&game).unwrap();
    assert_eq!(list.len(), 2);
    let ids: Vec<_> = list.iter().filter_map(|m| m.id.clone()).collect();
    assert!(ids.contains(&"sodium".to_string()));
    assert!(ids.contains(&"jei".to_string()));
}

#[test]
fn fabric_info_parsed() {
    let home = TempDir::new("rm_fabric_info");
    let _guard = HomeGuard::new(home.path());
    let p = home.join("sodium.jar");
    fabric_jar(&p, "sodium", "Sodium");

    let info = info_from_file(&p).unwrap();
    assert_eq!(info.id.as_deref(), Some("sodium"));
    assert_eq!(info.loader, Some(ModLoader::Fabric));
    assert_eq!(info.minecraft, Some(vec!["1.21.1".to_string()]));
    assert!(
        info.dependencies
            .iter()
            .any(|d| d.id == "sodium" && d.kind == "required")
    );
    assert!(
        info.dependencies
            .iter()
            .any(|d| d.fabric_api && d.id == "fabric-api")
    );
    assert!(
        info.dependencies
            .iter()
            .any(|d| d.kind == "optional" && d.id == "modmenu")
    );
}

#[test]
fn neoforge_info_parsed() {
    let home = TempDir::new("rm_neoforge_info");
    let _guard = HomeGuard::new(home.path());
    let p = home.join("jei.jar");
    neoforge_jar(&p, "jei", "JEI");

    let info = info_from_file(&p).unwrap();
    assert_eq!(info.id.as_deref(), Some("jei"));
    assert_eq!(info.loader, Some(ModLoader::NeoForge));
    assert_eq!(info.minecraft, Some(vec!["[1.21.1,1.21.2)".to_string()]));
    assert!(info.dependencies.iter().any(|d| d.id == "commonnetworking"));
    assert!(
        info.dependencies
            .iter()
            .any(|d| d.id == "optional_lib" && d.kind == "optional")
    );
}

#[test]
fn forge_info_parsed() {
    let home = TempDir::new("rm_forge_info");
    let _guard = HomeGuard::new(home.path());
    let p = home.join("jei.jar");
    let toml = |more: &str| {
        format!(
            r#"modLoader = "javafml"
license = "MIT"
[[mods]]
modId = "jei"
version = "1.0.0"
[[dependencies.jei]]
modId = "forge"
mandatory = true
versionRange = "[47,)"
[[dependencies.jei]]
modId = "minecraft"
mandatory = true
versionRange = "[1.20.1,1.21)"
[[dependencies.jei]]
modId = "patchouli"
mandatory = false
{more}"#
        )
    };
    write_zip(&p, &[("META-INF/mods.toml", toml("").as_bytes())]);
    let info = info_from_file(&p).unwrap();
    assert_eq!(info.id.as_deref(), Some("jei"));
    assert_eq!(info.loader, Some(ModLoader::Forge));
    assert_eq!(info.minecraft, Some(vec!["[1.20.1,1.21)".to_string()]));
    let [patchouli] = &info.dependencies[..] else {
        panic!("{:?}", info.dependencies);
    };
    assert_eq!(patchouli.kind, "optional");

    let neoforge = toml("[[dependencies.jei]]\nmodId = \"neoforge\"\n");
    write_zip(&p, &[("META-INF/mods.toml", neoforge.as_bytes())]);
    let info = info_from_file(&p).unwrap();
    assert_eq!(info.loader, Some(ModLoader::NeoForge));
    let (forge, neoforge) = (toml(""), toml(""));
    write_zip(
        &p,
        &[
            ("META-INF/mods.toml", forge.as_bytes()),
            ("META-INF/neoforge.mods.toml", neoforge.as_bytes()),
        ],
    );
    let info = info_from_file(&p).unwrap();
    assert_eq!(info.loader, Some(ModLoader::Universal));
}

#[test]
fn old_forge_info_parsed() {
    let home = TempDir::new("rm_mcmod_info");
    let _guard = HomeGuard::new(home.path());
    let p = home.join("jei_1.12.2-4.16.1.jar");
    let read = |text: &str| {
        write_zip(&p, &[("mcmod.info", text.as_bytes())]);
        info_from_file(&p).unwrap()
    };
    let one = r#"{"modid":"jei","name":"Just Enough Items","version":"4.16.1",
        "mcversion":"1.12.2","authorList":["mezz"],"description":"Items
        and recipes, a@b.c","logoFile":""}"#;
    let list = format!("\u{feff}[{one}]");
    let newer = format!(r#"{{"modListVersion": 2, "modList": [{one}]}}"#);
    for text in [list, newer] {
        let info = read(&text);
        assert_eq!(info.loader, Some(ModLoader::Forge));
        assert_eq!(info.id.as_deref(), Some("jei"));
        assert_eq!(info.version.as_deref(), Some("4.16.1"));
        assert_eq!(info.minecraft, Some(vec!["1.12.2".to_string()]));
        assert_eq!(info.authors, Some(vec!["mezz".to_string()]));
        assert!(info.description.unwrap().ends_with("a@b.c"));
    }
    let info = read(r#"[{"modid":"jei","version":"${version}","mcversion":"@MC@"}]"#);
    assert_eq!((info.version, info.id.as_deref()), (None, Some("jei")));
    assert!(!format!("{:?}", info.minecraft).contains('@'));
    // The version of the mod is not that of Minecraft
    let info = read(r#"[{"modid":"jei","version":"4.16.1"}]"#);
    assert_eq!(
        (info.version.as_deref(), info.minecraft),
        (Some("4.16.1"), None)
    );
    for broken in ["", "[]", "{", "[1]", r#"{"modList":{}}"#] {
        let info = read(broken);
        assert_eq!((info.loader, info.id), (Some(ModLoader::Forge), None));
    }
}

#[test]
fn decoy_fabric_ignored() {
    let home = TempDir::new("rm_decoy");
    let _guard = HomeGuard::new(home.path());
    let p = home.join("x.jar");
    decoy_neoforge(&p);

    let info = info_from_file(&p).unwrap();
    assert_eq!(info.loader, Some(ModLoader::NeoForge));
    assert_eq!(info.id.as_deref(), Some("x"));
}

#[test]
fn toggle_roundtrip() {
    let home = TempDir::new("rm_toggle");
    let _guard = HomeGuard::new(home.path());
    let p = home.join("m.jar");
    fabric_jar(&p, "m", "M");
    assert!(is_enabled(&p));

    let (p2, enabled) = toggle(&p).unwrap();
    assert!(!enabled);
    assert!(p2.to_string_lossy().ends_with(".jar.disabled"));

    let p3 = enable(&p2).unwrap();
    assert!(is_enabled(&p3));
    let p4 = disable(&p3).unwrap();
    assert!(!is_enabled(&p4));
}

#[test]
fn scan_includes_disabled() {
    let home = TempDir::new("rm_scan_disabled");
    let _guard = HomeGuard::new(home.path());
    let game = home.join("game");
    fabric_jar(&game.join("mods").join("a.jar"), "a", "A");
    fabric_jar(&game.join("mods").join("b.jar.disabled"), "b", "B");

    let list = scan(&game).unwrap();
    assert_eq!(list.len(), 2);
    let a = list.iter().find(|m| m.id.as_deref() == Some("a")).unwrap();
    let b = list.iter().find(|m| m.id.as_deref() == Some("b")).unwrap();
    assert!(a.enabled);
    assert!(!b.enabled);
}

#[test]
fn info_by_id_finds_and_misses() {
    let home = TempDir::new("rm_info_id");
    let _guard = HomeGuard::new(home.path());
    let dir = home.join("mods");
    fabric_jar(&dir.join("sodium.jar"), "sodium", "Sodium");

    assert!(info_by_id(&dir, "sodium").unwrap().is_some());
    assert!(info_by_id(&dir, "nope").unwrap().is_none());
}

#[test]
fn priority_parse_ok() {
    let p = Priority::parse("local").unwrap();
    assert!(p.includes(Source::Local));
    assert!(!p.includes(Source::Modrinth));
}

#[test]
fn priority_parse_rejects_unknown() {
    assert!(matches!(
        Priority::parse("bogus"),
        Err(ModError::InvalidArgument(_))
    ));
    assert!(matches!(
        Priority::parse(""),
        Err(ModError::InvalidArgument(_))
    ));
}

#[test]
fn priority_modrinth_gated() {
    let r = Priority::parse("modrinth");
    if cfg!(feature = "modrinth") {
        assert!(r.is_ok());
    } else {
        assert!(matches!(r, Err(ModError::InvalidArgument(_))));
    }
}

#[test]
fn fallback_placeholder() {
    let home = TempDir::new("rm_fallback_placeholder");
    let _guard = HomeGuard::new(home.path());
    let p = home.join("broken.jar");
    fs::write(&p, b"not a zip").unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let priority = Priority::parse("local").unwrap();
    let info = rt
        .block_on(rmlib::extra::resman::mods::info_priority(
            &p,
            &priority,
            &FallbackPolicy::Placeholder,
        ))
        .unwrap()
        .unwrap();
    assert_eq!(info.filename, "broken.jar");
    assert!(info.id.is_none());
}

#[test]
fn fallback_skip() {
    let home = TempDir::new("rm_fallback_skip");
    let _guard = HomeGuard::new(home.path());
    let p = home.join("broken.jar");
    fs::write(&p, b"not a zip").unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let priority = Priority::parse("local").unwrap();
    let res = rt
        .block_on(rmlib::extra::resman::mods::info_priority(
            &p,
            &priority,
            &FallbackPolicy::Skip,
        ))
        .unwrap();
    assert!(res.is_none());
}

#[test]
fn fields_parse() {
    let f = parse_fields("id,name,version").unwrap();
    assert_eq!(f, vec![Field::Id, Field::Name, Field::Version]);
    assert!(parse_fields("bogus").is_err());
}

#[test]
fn format_json_and_plain() {
    let home = TempDir::new("rm_format");
    let _guard = HomeGuard::new(home.path());
    let dir = home.join("mods");
    fabric_jar(&dir.join("sodium.jar"), "sodium", "Sodium");

    let json = info_file_as(&dir.join("sodium.jar"), None, Format::Json).unwrap();
    assert!(json.contains("\"sodium\""));

    let plain = info_file_as(
        &dir.join("sodium.jar"),
        Some(&[Field::Id, Field::Name]),
        Format::Plain,
    )
    .unwrap();
    assert!(plain.contains("id: sodium"));
    assert!(plain.contains("name: Sodium"));
}

#[test]
fn missing_file_is_not_found() {
    let home = TempDir::new("rm_missing");
    let _guard = HomeGuard::new(home.path());
    let p = home.join("nope.jar");
    assert!(matches!(info_from_file(&p), Err(ModError::NotFound(_))));
}

#[test]
fn empty_dir_scan_ok() {
    let home = TempDir::new("rm_empty");
    let _guard = HomeGuard::new(home.path());
    assert!(scan(&home.join("game")).unwrap().is_empty());
    assert!(scan_dir(&home.join("no_such_dir")).unwrap().is_empty());
}

#[test]
fn universal_mod_detected() {
    let home = TempDir::new("rm_universal");
    let _guard = HomeGuard::new(home.path());
    let p = home.join("lambdynlights.jar");

    let fmj = r#"{"schemaVersion":1,"id":"lambdynlights","version":"4.13.0","name":"LambDynamicLights","description":"d","authors":["LambdAurora"],"license":"Lambda License"}"#;
    let toml = r#"modLoader = "javafml"
loaderVersion = "[1,)"
license = "Lambda License"
[[mods]]
modId = "lambdynlights"
version = "4.13.0"
displayName = "LambDynamicLights"
description = "d"
authors = "LambdAurora"
"#;
    write_zip(
        &p,
        &[
            ("fabric.mod.json", fmj.as_bytes()),
            ("META-INF/neoforge.mods.toml", toml.as_bytes()),
        ],
    );

    let info = info_from_file(&p).unwrap();
    assert_eq!(info.id.as_deref(), Some("lambdynlights"));
    assert_eq!(info.loader, Some(ModLoader::Universal));
}

#[test]
fn decoy_still_reports_neoforge() {
    let home = TempDir::new("rm_decoy_not_universal");
    let _guard = HomeGuard::new(home.path());
    let p = home.join("x.jar");
    decoy_neoforge(&p);
    let info = info_from_file(&p).unwrap();
    assert_eq!(info.loader, Some(ModLoader::NeoForge));
}

#[test]
fn scan_priority_dir_uses_dir_directly() {
    let home = TempDir::new("rm_scan_priority_dir");
    let _guard = HomeGuard::new(home.path());
    let dir = home.join("mods");
    fabric_jar(&dir.join("a.jar"), "a", "A");
    fabric_jar(&dir.join("b.jar"), "b", "B");

    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let priority = Priority::parse("local").unwrap();
    let list = rt
        .block_on(rmlib::extra::resman::mods::scan_priority_dir(
            &dir,
            &priority,
            &FallbackPolicy::default(),
        ))
        .unwrap();
    assert_eq!(list.len(), 2);
}

#[test]
fn scan_priority_dir_missing_dir_empty() {
    let home = TempDir::new("rm_scan_priority_dir_missing");
    let _guard = HomeGuard::new(home.path());
    let dir = home.join("nope");

    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let priority = Priority::parse("local").unwrap();
    let list = rt
        .block_on(rmlib::extra::resman::mods::scan_priority_dir(
            &dir,
            &priority,
            &FallbackPolicy::default(),
        ))
        .unwrap();
    assert!(list.is_empty());
}

#[test]
fn oversized_entries_do_not_hide_the_mod() {
    let home = TempDir::new("mods_oversized");
    let _guard = HomeGuard::new(home.path());
    let mods = home.join("mods");
    let big = vec![b' '; 9 * 1024 * 1024];
    let meta =
        br#"{"schemaVersion":1,"id":"icon","version":"1.0","name":"Icon","icon":"icon.png"}"#;
    write_zip(
        &mods.join("a-icon.jar"),
        &[("fabric.mod.json", meta), ("icon.png", &big)],
    );
    let mut big_meta = meta.to_vec();
    big_meta.extend_from_slice(&big);
    write_zip(&mods.join("b-meta.jar"), &[("fabric.mod.json", &big_meta)]);

    let list = scan_dir(&mods).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].name.as_deref(), Some("Icon"));
    assert!(list[0].icon.is_none());
    assert_eq!(list[1].filename, "b-meta.jar");
    assert!(list[1].name.is_none());
}

const QUILT_MOD: &str = r#"{"schema_version": 1, "quilt_loader": {
    "group": "org.example", "id": "example", "version": "1.2.0",
    "metadata": {
        "name": "Example", "description": "A mod",
        "contributors": {"Ann": "Owner", "Bob": ["Author", "Tester"]},
        "license": {"name": "Mozilla", "id": "MPL-2.0"}, "icon": "icon.png"
    },
    "depends": [
        {"id": "quilt_loader", "versions": ">=0.19"},
        {"id": "minecraft", "versions": {"any": ["1.20", "1.20.1"]}},
        {"id": "org.quiltmc.qsl:quilted_fabric_api", "versions": "*"},
        "plain",
        {"id": "extra", "versions": ["1", "2"], "optional": true}
    ]}}"#;

#[test]
fn quilt_info_parsed() {
    let tmp = TempDir::new("rm_quilt");
    let _home = HomeGuard::new(tmp.path());
    let jar = tmp.join("q.jar");
    write_zip(
        &jar,
        &[
            ("quilt.mod.json", QUILT_MOD.as_bytes()),
            ("icon.png", b"png"),
        ],
    );
    let info = info_from_file(&jar).unwrap();
    assert_eq!(info.loader, Some(ModLoader::Quilt));
    assert_eq!(info.loader.unwrap().as_str(), "quilt");
    assert_eq!(info.id.as_deref(), Some("example"));
    assert_eq!(info.name.as_deref(), Some("Example"));
    assert_eq!(info.version.as_deref(), Some("1.2.0"));
    assert_eq!(info.description.as_deref(), Some("A mod"));
    assert_eq!(info.license.as_deref(), Some("MPL-2.0"));
    assert_eq!(info.authors.unwrap(), ["Ann", "Bob"]);
    assert_eq!(info.minecraft.unwrap(), ["1.20", "1.20.1"]);
    assert_eq!(fs::read(info.icon.unwrap()).unwrap(), b"png");
    let dependencies: Vec<_> = info
        .dependencies
        .iter()
        .map(|d| (&*d.id, &*d.kind, d.version_range.as_deref(), d.fabric_api))
        .collect();
    assert_eq!(
        dependencies,
        [
            ("quilted_fabric_api", "required", Some("*"), true),
            ("plain", "required", None, false),
            ("extra", "optional", Some("1, 2"), false),
        ]
    );
}

#[test]
fn a_jar_for_fabric_and_quilt_stays_a_fabric_mod() {
    let tmp = TempDir::new("rm_quilt_both");
    let _home = HomeGuard::new(tmp.path());
    let fabric = r#"{"schemaVersion":1,"id":"fab","version":"1.0"}"#;
    let quilt = ("quilt.mod.json", QUILT_MOD.as_bytes());
    let both = tmp.join("both.jar");
    write_zip(&both, &[("fabric.mod.json", fabric.as_bytes()), quilt]);
    let info = info_from_file(&both).unwrap();
    assert_eq!(info.loader, Some(ModLoader::Fabric));
    assert_eq!(info.id.as_deref(), Some("fab"));

    let decoy = fabric.replace("fab", "fab-wrongloader");
    let only = tmp.join("only.jar");
    write_zip(&only, &[("fabric.mod.json", decoy.as_bytes()), quilt]);
    assert_eq!(
        info_from_file(&only).unwrap().loader,
        Some(ModLoader::Quilt)
    );

    let empty = tmp.join("empty.jar");
    write_zip(&empty, &[("quilt.mod.json", b"{}")]);
    assert!(info_from_file(&empty).is_err());
}

#[test]
fn placeholders_in_mods_toml_are_not_shown() {
    let home = TempDir::new("rm_placeholders");
    let _guard = HomeGuard::new(home.path());
    let toml = |version: &str| {
        format!(
            r#"license = "${{license}}"
            [[mods]]
            modId = "a"
            version = "{version}"
            description = "${{about}}"
            [[dependencies.a]]
            modId = "minecraft"
            versionRange = "${{minecraft}}""#
        )
    };
    let info = |version: &str, manifest: &str| {
        let path = home.join("a.jar");
        write_zip(
            &path,
            &[
                ("META-INF/neoforge.mods.toml", toml(version).as_bytes()),
                ("META-INF/MANIFEST.MF", manifest.as_bytes()),
            ],
        );
        info_from_file(&path).unwrap()
    };
    let manifest = "Manifest-Version: 1.0\r\nImplementation-Version: 3.4.5\r\n";
    let known = info("${file.jarVersion}", manifest);
    assert_eq!(known.version.as_deref(), Some("3.4.5"));
    assert_eq!((known.minecraft, known.description), (None, None));
    assert_eq!(known.license, None);
    let long = "Implementation-Version: 3.4.5+a-very-long-name-of-a-branch-and-a-num\r\n ber\r\n";
    let long = info("${file.jarVersion}", long).version.unwrap();
    assert!(long.ends_with("-and-a-number"), "{long}");
    let unknown = [
        ("${file.jarVersion}", ""),
        ("${file.jarVersion}", "Implementation-Version: ${version}"),
        ("${file.jarVersion}", "Implementation-Version: "),
        ("${version}", manifest),
    ];
    for (version, manifest) in unknown {
        assert_eq!(info(version, manifest).version, None);
    }
}

#[test]
fn the_version_of_a_mod_is_not_that_of_minecraft() {
    let home = TempDir::new("rm_guess");
    let _guard = HomeGuard::new(home.path());
    for (file, version, minecraft) in [
        ("own.jar", "1.2.3", None),
        ("own.jar", "1.2.3+mc1.21.1", Some("1.21.1")),
        ("own-1.0+mc1.20.jar", "1.2.3", Some("1.20")),
        ("1.21.1-0.6.0.jar", "0.6.0", Some("1.21.1")),
        ("1.21.jar", "0.6.0", Some("1.21")),
    ] {
        let path = home.join(file);
        let json = format!(r#"{{"id":"own","version":"{version}"}}"#);
        write_zip(&path, &[("fabric.mod.json", json.as_bytes())]);
        let found = info_from_file(&path).unwrap().minecraft;
        let expected = minecraft.map(|version| vec![version.to_string()]);
        assert_eq!(found, expected, "{file} {version}");
    }
}

#[test]
fn json_that_fabric_accepts_is_read() {
    let home = TempDir::new("rm_lenient");
    let _guard = HomeGuard::new(home.path());
    let json = "{\"id\":\"a\",\"name\":\"A\",\"version\":\"1.0\",\"description\":\"two\nlines\"}";
    for text in [json.to_string(), format!("\u{feff}{json}")] {
        let path = home.join("a.jar");
        write_zip(&path, &[("fabric.mod.json", text.as_bytes())]);
        let info = info_from_file(&path).unwrap();
        assert_eq!(info.name.as_deref(), Some("A"));
        assert_eq!(info.description.as_deref(), Some("two lines"));
    }
}

#[test]
fn a_mod_is_shown_without_an_icon_that_cannot_be_saved() {
    let home = TempDir::new("rm_no_icon");
    let _guard = HomeGuard::new(home.path());
    let path = home.join("a.jar");
    // Too long for the name of a file
    let id = "a".repeat(300);
    let json = format!(r#"{{"id":"{id}","name":"A","version":"1.0","icon":"i.png"}}"#);
    write_zip(
        &path,
        &[("fabric.mod.json", json.as_bytes()), ("i.png", b"png")],
    );
    let info = info_from_file(&path).unwrap();
    assert_eq!((info.name.as_deref(), info.icon), (Some("A"), None));
}

#[test]
fn escape_sequences_do_not_move_the_columns() {
    let home = TempDir::new("rm_escapes");
    let _guard = HomeGuard::new(home.path());
    let game = home.join("game");
    for (file, name) in [("a.jar", "\\u001b[31mRed"), ("b.jar", "Plain name")] {
        let json = format!(r#"{{"id":"a","name":"{name}","version":"1.0"}}"#);
        write_zip(
            &game.join("mods").join(file),
            &[("fabric.mod.json", json.as_bytes())],
        );
    }
    let fields = [Field::Name, Field::Version];
    let table = scan_as(&game.join("mods"), Some(&fields), Format::Table).unwrap();
    let columns: Vec<_> = table
        .lines()
        .filter_map(|line| line.find('|').or(line.find("1.0")))
        .collect();
    assert!(!table.contains('\u{1b}'), "{table:?}");
    assert_eq!(columns.len(), 3, "{table}");
    assert!(columns.iter().all(|at| *at == columns[0]), "{table}");
}
