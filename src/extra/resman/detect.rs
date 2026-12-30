//! What a file or folder is, told by what is in it.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;

const MANIFEST_LIMIT: u64 = 256 * 1024;
const PACK_LIMIT: u64 = 16 << 20;
const MAX_ENTRIES: usize = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FileKind {
    Mod,
    Plugin,
    ServerJar,
    Modpack,
    Resourcepack,
    Shader,
    Datapack,
    World,
}

/// What `path` is, in the order of [`FileKind`]; several if it is several things,
/// empty if nothing is known of it or it cannot be read.
///
/// A jar with code of its own brings `assets` and `data` along: it is not taken for
/// a resource or data pack.
pub fn detect(path: &Path) -> Vec<FileKind> {
    if path.is_dir() {
        of_directory(path)
    } else {
        of_zip(path).unwrap_or_default()
    }
}

fn of_directory(path: &Path) -> Vec<FileKind> {
    let mut found = Vec::new();
    if path.join("pack.mcmeta").is_file() {
        if path.join("assets").is_dir() {
            found.push(FileKind::Resourcepack);
        }
        if path.join("data").is_dir() {
            found.push(FileKind::Datapack);
        }
    }
    if path.join("shaders").is_dir() {
        found.push(FileKind::Shader);
    }
    if path.join("level.dat").is_file() {
        found.push(FileKind::World);
    }
    found
}

fn of_zip(path: &Path) -> Option<Vec<FileKind>> {
    if !path.is_file() {
        return None;
    }
    let mut zip = zip::ZipArchive::new(File::open(path).ok()?).ok()?;
    if zip.len() > MAX_ENTRIES {
        return None;
    }
    let names: Vec<String> = zip.file_names().flatten().map(String::from).collect();
    let names: BTreeSet<&str> = names.iter().map(String::as_str).collect();
    let has = |name: &str| names.contains(name);
    let below = |dir: &str| {
        names
            .range(dir..)
            .next()
            .is_some_and(|name| name.starts_with(dir))
    };

    let mut found = Vec::new();
    let mods = [
        "fabric.mod.json",
        "quilt.mod.json",
        "META-INF/mods.toml",
        "META-INF/neoforge.mods.toml",
        "mcmod.info",
    ];
    if mods.into_iter().any(has) {
        found.push(FileKind::Mod);
    }
    if has("plugin.yml") || has("paper-plugin.yml") {
        found.push(FileKind::Plugin);
    }
    if main_class(&mut zip).is_some_and(|main| is_server(&main)) {
        found.push(FileKind::ServerJar);
    }
    if has("modrinth.index.json") || is_curseforge(&mut zip) {
        found.push(FileKind::Modpack);
    }
    if found.is_empty() {
        if has("pack.mcmeta") {
            if below("assets/") {
                found.push(FileKind::Resourcepack);
            }
            if below("data/") {
                found.push(FileKind::Datapack);
            }
        }
        if below("shaders/") {
            found.push(FileKind::Shader);
        }
        // A backup made by rmlib has the Nether and End beside the world
        let backup = has("rml-backup.json") && has("world/level.dat");
        if backup || world_root(names.iter().copied()).is_some() {
            found.push(FileKind::World);
        }
    }
    Some(found)
}

/// Mods and packs can have a `manifest.json` of their own.
fn is_curseforge(zip: &mut zip::ZipArchive<File>) -> bool {
    let Ok(entry) = zip.by_name("manifest.json") else {
        return false;
    };
    let manifest: Option<serde_json::Value> = serde_json::from_reader(entry.take(PACK_LIMIT)).ok();
    manifest.is_some_and(|m| m["manifestType"] == "minecraftModpack")
}

fn main_class(zip: &mut zip::ZipArchive<File>) -> Option<String> {
    let mut bytes = Vec::new();
    let entry = zip.by_name("META-INF/MANIFEST.MF").ok()?;
    entry.take(MANIFEST_LIMIT).read_to_end(&mut bytes).ok()?;
    // Long lines go on in the next one, after a space
    let text = String::from_utf8_lossy(&bytes)
        .replace("\r\n", "\n")
        .replace("\n ", "");
    let main = text.lines().find_map(|l| l.strip_prefix("Main-Class:"))?;
    Some(main.trim().to_string())
}

fn is_server(main: &str) -> bool {
    [
        "net.minecraft.server.",
        "net.minecraft.bundler.",
        "com.mojang.minecraft.server.",
        "net.fabricmc.installer.ServerLauncher",
        "net.fabricmc.loader.",
        "org.quiltmc.loader.",
        // Not all of Forge: its installer is no server
        "net.minecraftforge.fml.relauncher.",
        "net.minecraftforge.bootstrap.",
        "cpw.mods.fml.relauncher.",
        "io.papermc.paperclip.",
        "com.destroystokyo.paperclip.",
        "org.bukkit.",
    ]
    .iter()
    .any(|start| main.starts_with(start))
}

/// Where in a zip the world is: `""` or its only folder with a `/`. The folders
/// that Bukkit keeps beside a world may be there too.
pub(crate) fn world_root<'a>(names: impl Iterator<Item = &'a str> + Clone) -> Option<String> {
    if names.clone().any(|name| name == "level.dat") {
        return Some(String::new());
    }
    let tops: BTreeSet<&str> = names
        .clone()
        .filter_map(|name| name.split_once('/').map(|(top, _)| top))
        .filter(|top| *top != "__MACOSX")
        .collect();
    let world = tops.iter().find(|world| {
        tops.iter().all(|top| {
            top.strip_prefix(**world)
                .is_some_and(|rest| ["", "_nether", "_the_end"].contains(&rest))
        })
    })?;
    let level = format!("{world}/level.dat");
    names
        .clone()
        .any(|name| name == level)
        .then(|| format!("{world}/"))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::FileKind::*;
    use super::*;

    fn kinds(files: &[(&str, &str)]) -> Vec<FileKind> {
        let tmp = tempfile::tempdir().unwrap();
        // The name tells nothing
        let path = tmp.path().join("file.txt");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        for (name, text) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        detect(&path)
    }

    fn of(names: &[&str]) -> Vec<FileKind> {
        let files: Vec<_> = names.iter().map(|name| (*name, "")).collect();
        kinds(&files)
    }

    #[test]
    fn each_kind_is_told() {
        for name in [
            "fabric.mod.json",
            "quilt.mod.json",
            "META-INF/mods.toml",
            "META-INF/neoforge.mods.toml",
            "mcmod.info",
        ] {
            assert_eq!(of(&[name, "pack.mcmeta", "assets/a/x"]), [Mod], "{name}");
        }
        assert_eq!(of(&["plugin.yml"]), [Plugin]);
        assert_eq!(of(&["paper-plugin.yml"]), [Plugin]);
        assert_eq!(of(&["fabric.mod.json", "plugin.yml"]), [Mod, Plugin]);
        for main in [
            "net.minecraft.server.MinecraftServer",
            "net.minecraft.bundler.Main",
            "net.minecraftforge.fml.relauncher.ServerLaunchWrapper",
            "net.minecraftforge.bootstrap.shim.Main",
            "cpw.mods.fml.relauncher.ServerLaunchWrapper",
            "io.papermc.paperclip.Main",
            "org.bukkit.craftbukkit.Main",
        ] {
            let manifest = format!("Manifest-Version: 1.0\r\nMain-Class: {main}\r\n");
            assert_eq!(kinds(&[("META-INF/MANIFEST.MF", &manifest)]), [ServerJar]);
        }
        for main in [
            "net.minecraft.client.Main",
            "net.minecraftforge.installer.SimpleInstaller",
        ] {
            let manifest = format!("Main-Class: {main}\n");
            assert!(kinds(&[("META-INF/MANIFEST.MF", &manifest)]).is_empty());
        }
        assert_eq!(of(&["modrinth.index.json", "overrides/x"]), [Modpack]);
        let curseforge = r#"{"manifestType": "minecraftModpack"}"#;
        assert_eq!(kinds(&[("manifest.json", curseforge)]), [Modpack]);
        assert!(kinds(&[("manifest.json", "{}")]).is_empty());
        assert_eq!(of(&["pack.mcmeta", "assets/a/x"]), [Resourcepack]);
        assert_eq!(of(&["pack.mcmeta", "data/a/x"]), [Datapack]);
        assert_eq!(
            of(&["pack.mcmeta", "data/a", "assets/a"]),
            [Resourcepack, Datapack]
        );
        assert_eq!(of(&["shaders/final.fsh"]), [Shader]);
        assert_eq!(of(&["level.dat", "region/r"]), [World]);
        assert_eq!(of(&["My/level.dat", "My/region/r"]), [World]);
        assert_eq!(of(&["w/level.dat", "w_nether/level.dat"]), [World]);
        assert_eq!(
            of(&["rml-backup.json", "world/level.dat", "nether/x"]),
            [World]
        );
        assert!(of(&["a/level.dat", "b/level.dat"]).is_empty());
        assert!(of(&["a/b/level.dat"]).is_empty());
        assert!(of(&["readme.txt"]).is_empty());
    }

    #[test]
    fn folders_and_what_cannot_be_read() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(detect(tmp.path()).is_empty());
        assert!(detect(&tmp.path().join("absent")).is_empty());
        std::fs::write(tmp.path().join("level.dat"), "x").unwrap();
        assert_eq!(detect(tmp.path()), [World]);
        assert!(detect(&tmp.path().join("level.dat")).is_empty());
    }
}
