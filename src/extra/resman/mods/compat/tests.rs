use std::io::{Cursor, Write};
use std::path::Path;

use serde_json::{Value, json};

use super::*;
use crate::extra::instances::Loader;

fn jar(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn fabric_jar(metadata: Value) -> Vec<u8> {
    jar(&[("fabric.mod.json", metadata.to_string().as_bytes())])
}

/// Writes the files; those with `+` before the name are the changed ones.
fn files(dir: &Path, list: &[(&str, Vec<u8>)]) -> Vec<ModFile> {
    let write = |(name, data): &(&str, Vec<u8>)| {
        let (changed, name) = match name.strip_prefix('+') {
            Some(name) => (true, name),
            None => (false, *name),
        };
        let path = dir.join(name);
        std::fs::write(&path, data).unwrap();
        ModFile {
            path,
            name: name.to_string(),
            changed,
        }
    };
    list.iter().map(write).collect()
}

/// `file > id wanted, version`, with `x` instead of `>` for what does not work.
fn found(list: &[(&str, Vec<u8>)], loader: Loader, platform: &[(&str, &str)]) -> Vec<String> {
    let temp = tempfile::tempdir().unwrap();
    conflicts(&files(temp.path(), list), loader, platform)
        .into_iter()
        .map(|c| {
            let sign = if c.breaks { 'x' } else { '>' };
            format!("{} {sign} {} {}, {}", c.file, c.id, c.wanted, c.version)
        })
        .collect()
}

#[test]
fn fabric_mods_that_do_not_accept_each_other() {
    let extra = json!({"id": "extra", "version": "1", "depends": {
        "sodium": "0.9.2+mc26.2", "minecraft": ">=26", "java": ">=99", "absent": "1"}});
    let iris = json!({"id": "iris", "version": "1.11.4"});
    let sodium = |version: &str| json!({"id": "sodium", "version": version, "breaks": {"iris": ["<=1.11.4", "2.x"]}});
    let all = |sodium_name: &'static str, version: &str| {
        [
            ("extra.jar", fabric_jar(extra.clone())),
            ("iris.jar", fabric_jar(iris.clone())),
            (sodium_name, fabric_jar(sodium(version))),
            ("text.jar", b"no archive".to_vec()),
        ]
    };
    let check = |list: &[(&str, Vec<u8>)]| found(list, Loader::Fabric, &[("minecraft", "26.2")]);
    assert_eq!(
        check(&all("+sodium.jar", "0.9.4+mc26.2")),
        [
            "extra.jar > sodium 0.9.2+mc26.2, 0.9.4+mc26.2",
            "sodium.jar x iris <=1.11.4 or 2.x, 1.11.4",
        ]
    );
    // It was so before
    assert!(check(&all("sodium.jar", "0.9.4+mc26.2")).is_empty());
    assert_eq!(check(&all("+sodium.jar", "0.9.2+mc26.2")).len(), 1);
}

#[test]
fn the_loader_and_the_game_count_for_changed_mods() {
    let needs = json!({"id": "a", "version": "1", "depends": {
        "fabricloader": ">=0.17", "minecraft": "~1.21.1"}});
    let platform = [("fabricloader", "0.16.9"), ("minecraft", "1.21.1")];
    let check = |name| {
        found(
            &[(name, fabric_jar(needs.clone()))],
            Loader::Fabric,
            &platform,
        )
    };
    assert_eq!(check("+a.jar"), ["a.jar > fabricloader >=0.17, 0.16.9"]);
    assert!(check("a.jar").is_empty());
}

#[test]
fn a_packed_or_provided_mod_is_enough() {
    let user = fabric_jar(json!({"id": "user", "version": "1", "depends": {"lib": ">=2"}}));
    let old = fabric_jar(json!({"id": "lib", "version": "1"}));
    let new = fabric_jar(json!({"id": "lib", "version": "2"}));
    let middle = json!({"id": "middle", "version": "1", "jars": [{"file": "in/lib.jar"}]});
    let middle = jar(&[
        ("fabric.mod.json", middle.to_string().as_bytes()),
        ("in/lib.jar", &new),
    ]);
    let outer = json!({"id": "outer", "version": "1", "jars": [{"file": "middle.jar"}]});
    let outer = jar(&[
        ("fabric.mod.json", outer.to_string().as_bytes()),
        ("middle.jar", &middle),
    ]);
    let fork = fabric_jar(json!({"id": "fork", "version": "2.5", "provides": ["lib"]}));
    let check = |more: Vec<(&str, Vec<u8>)>| {
        let mut list = vec![("+user.jar", user.clone()), ("lib.jar", old.clone())];
        list.extend(more);
        found(&list, Loader::Fabric, &[])
    };
    assert_eq!(check(vec![]), ["user.jar > lib >=2, 1"]);
    assert!(check(vec![("outer.jar", outer)]).is_empty());
    assert!(check(vec![("fork.jar", fork)]).is_empty());
}

#[test]
fn quilt_reads_its_own_file_first() {
    let quilt = json!({"quilt_loader": {"id": "q", "version": "1", "depends": [
        "quilt_loader",
        {"id": "org.x:lib", "versions": "1.0.0"},
        {"id": "other", "versions": {"all": [">=1.0.0", "<2.0.0"]}},
        {"id": "lib", "versions": ">=9", "unless": "q"},
        [{"id": "lib", "versions": ">=9"}]
    ]}});
    let quilt = jar(&[
        ("quilt.mod.json", quilt.to_string().as_bytes()),
        (
            "fabric.mod.json",
            br#"{"id":"q","version":"1","depends":{"lib":">=5"}}"#,
        ),
    ]);
    let lib = |version: &str| fabric_jar(json!({"id": "lib", "version": version}));
    let other = |version: &str| fabric_jar(json!({"id": "other", "version": version}));
    let check = |loader, lib_version, other_version| {
        let list = [
            ("+q.jar", quilt.clone()),
            ("lib.jar", lib(lib_version)),
            ("other.jar", other(other_version)),
        ];
        found(&list, loader, &[])
    };
    assert!(check(Loader::Quilt, "1.5", "1.5").is_empty());
    assert_eq!(
        check(Loader::Quilt, "2.0", "2.0"),
        [
            "q.jar > lib 1.0.0, 2.0",
            "q.jar > other >=1.0.0 and <2.0.0, 2.0"
        ]
    );
    assert_eq!(check(Loader::Fabric, "1.5", "1"), ["q.jar > lib >=5, 1.5"]);
}

#[test]
fn neoforge_mods_that_do_not_accept_each_other() {
    let user = r#"
        [[mods]]
        modId = "user"
        version = "1.0"
        [[dependencies.user]]
        modId = "neoforge"
        type = "required"
        versionRange = "[21.1.100,)"
        [[dependencies.user]]
        modId = "lib"
        type = "optional"
        versionRange = "[2.0,3.0)"
        [[dependencies.user]]
        modId = "bad"
        type = "incompatible"
        [[dependencies.user]]
        modId = "server_only"
        type = "required"
        versionRange = "[9,)"
        side = "SERVER"
    "#;
    let user = jar(&[("META-INF/neoforge.mods.toml", user.as_bytes())]);
    let other = |id: &str, version: &str| {
        let toml = format!("[[mods]]\nmodId = \"{id}\"\nversion = \"{version}\"\n");
        jar(&[
            ("META-INF/mods.toml", toml.as_bytes()),
            (
                "META-INF/MANIFEST.MF",
                b"A: b\r\nImplementation-Version: 3.0\r\n",
            ),
        ])
    };
    let list = [
        ("+user.jar", user),
        ("lib.jar", other("lib", "${file.jarVersion}")),
        ("bad.jar", other("bad", "1")),
        ("server.jar", other("server_only", "1")),
    ];
    assert_eq!(
        found(&list, Loader::NeoForge, &[("neoforge", "21.1.9")]),
        [
            "user.jar > neoforge [21.1.100,), 21.1.9",
            "user.jar > lib [2.0,3.0), 3.0",
            "user.jar x bad (,), 1",
        ]
    );
}

#[test]
fn forge_mods_that_do_not_accept_each_other() {
    let user = r#"
        [[mods]]
        modId = "user"
        version = "1"
        [[dependencies.user]]
        modId = "forge"
        mandatory = true
        versionRange = "[47.4,)"
        [[dependencies.user]]
        modId = "lib"
        mandatory = false
        versionRange = "[2.0,3.0)"
    "#;
    let lib = |file: &str, version: &str| {
        let toml = format!("[[mods]]\nmodId = \"lib\"\nversion = \"{version}\"\n");
        jar(&[(file, toml.as_bytes())])
    };
    let user = jar(&[("META-INF/mods.toml", user.as_bytes())]);
    let list = [
        ("+user.jar", user),
        ("lib.jar", lib("META-INF/mods.toml", "3.0")),
        ("neo.jar", lib("META-INF/neoforge.mods.toml", "2.5")),
        ("old.jar", jar(&[("mcmod.info", b"[{\"modid\":\"lib\"}]")])),
    ];
    assert_eq!(
        found(&list, Loader::Forge, &[("forge", "47.1.0")]),
        [
            "user.jar > forge [47.4,), 47.1.0",
            "user.jar > lib [2.0,3.0), 3.0"
        ]
    );
    assert_eq!(
        found(&list, Loader::Forge, &[("forge", "47.4.32")]).len(),
        1
    );
}

#[test]
fn odd_metadata_is_read_as_by_the_loader() {
    let platform = [("minecraft", "26.2")];
    let mut broken =
        br#"{"id":"a","version":"1","depends":{"minecraft":">=99"},"text":"1\n2 "#.to_vec();
    broken.splice(broken.len() - 4..broken.len() - 2, *b"\n");
    broken.extend(b"\xff\"}");
    let list = [("+a.jar", jar(&[("fabric.mod.json", &broken)]))];
    assert_eq!(found(&list, Loader::Fabric, &platform).len(), 1);

    let server = json!({"id": "a", "version": "1", "environment": "SERVER",
        "depends": {"minecraft": ">=99"}});
    let list = [("+a.jar", fabric_jar(server))];
    assert!(found(&list, Loader::Fabric, &platform).is_empty());
    let server = json!({"minecraft": {"environment": "dedicated_server"},
        "quilt_loader": {"id": "a", "version": "1",
            "depends": [{"id": "minecraft", "versions": ">=99"}]}});
    let server = jar(&[("quilt.mod.json", server.to_string().as_bytes())]);
    assert!(found(&[("+a.jar", server)], Loader::Quilt, &platform).is_empty());

    // Fabric compares such a version as a text, Quilt has an order for it
    let list = [
        (
            "+a.jar",
            fabric_jar(json!({"id": "a", "version": "1", "depends": {"lib": ">=1.0"}})),
        ),
        (
            "lib.jar",
            fabric_jar(json!({"id": "lib", "version": "1.6_hotfix"})),
        ),
    ];
    assert_eq!(found(&list, Loader::Fabric, &[]).len(), 1);
    assert!(found(&list, Loader::Quilt, &[]).is_empty());
}

#[test]
fn the_newest_mod_counts_for_neoforge() {
    let with = |id: &str, version: &str, more: &str, packed: Option<&[u8]>| {
        let toml = format!("[[mods]]\nmodId = \"{id}\"\nversion = \"{version}\"\n{more}");
        let mut entries = vec![("META-INF/neoforge.mods.toml", toml.as_bytes())];
        if let Some(packed) = packed {
            let list = br#"{"jars": [{"path": "in.jar"}, {"path": "in.jar"}]}"#;
            entries.extend([
                ("META-INF/jarjar/metadata.json", &list[..]),
                ("in.jar", packed),
            ]);
        }
        jar(&entries)
    };
    let needs = "[[dependencies.user]]\nmodId = \"lib\"\nversionRange = \"[2.0,3.0)\"\n";
    let lib = |version: &str| with("lib", version, "", None);
    let check = |packed: &str, alone: &str| {
        let list = [
            ("+lib.jar", lib(alone)),
            ("user.jar", with("user", "1", needs, Some(&lib(packed)))),
        ];
        found(&list, Loader::NeoForge, &[])
    };
    assert!(check("2.5", "1.0").is_empty());
    assert_eq!(check("2.5", "3.0"), ["user.jar > lib [2.0,3.0), 3.0"]);
    assert_eq!(check("3.1", "2.0"), ["user.jar > lib [2.0,3.0), 3.1"]);
    assert!(check("${unknown}", "3.0").is_empty());
}

#[test]
fn a_deeply_nested_version_does_not_end_the_program() {
    let long = "1-".repeat(200_000) + "1";
    assert_eq!(super::maven::order(&long, &long), std::cmp::Ordering::Equal);
    assert_eq!(super::maven::fits("[1,)", "1.2"), Some(true));
}
