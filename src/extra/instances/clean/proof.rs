//! What shows that a file or a directory is the launcher's own.

use std::borrow::Cow;
use std::path::Path;

use serde_json::Value;

use super::files::{Area, entries, name};
use super::references::Profile;
use crate::core::version::install::sha1_file;

/// Files that only the root directory of a launcher holds.
const LAUNCHER_FILES: [&str; 5] = [
    "launcher_profiles.json",
    "launcher_accounts.json",
    "launcher_accounts_microsoft_store.json",
    "prismlauncher.cfg",
    "multimc.cfg",
];

/// Why `dir` seems to be shared with another launcher.
pub(super) fn foreign(dir: &Path) -> Option<String> {
    if dir
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case(".minecraft"))
    {
        return Some(format!(
            "{} is in a .minecraft directory, which other launchers use",
            dir.display()
        ));
    }
    dir.ancestors()
        .flat_map(|parent| LAUNCHER_FILES.map(|file| parent.join(file)))
        .find(|marker| marker.symlink_metadata().is_ok())
        .map(|marker| {
            format!(
                "{} seems to belong to another launcher: {} is there",
                dir.display(),
                marker.display()
            )
        })
}

/// `group…/artifact/version/artifact-version[-classifier].jar`
pub(super) fn maven_jar(parts: &[Cow<'_, str>]) -> bool {
    parts
        .split_last()
        .is_some_and(|(file, dirs)| maven_file(dirs, file))
}

fn maven_file(dirs: &[Cow<'_, str>], file: &str) -> bool {
    let [_, .., artifact, version] = dirs else {
        return false;
    };
    file.strip_suffix(".jar")
        .and_then(|stem| stem.strip_prefix(artifact.as_ref()))
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.strip_prefix(version.as_ref()))
        .is_some_and(|classifier| {
            classifier.is_empty() || (classifier.len() > 1 && classifier.starts_with('-'))
        })
}

pub(super) fn native_file(name: &str) -> bool {
    [".so", ".dll", ".dylib", ".jnilib"]
        .iter()
        .any(|extension| name.ends_with(extension))
        || name.contains(".so.")
}

/// Native libraries and nothing else, in no directory that was empty before.
pub(super) fn natives(dir: &Path) -> bool {
    let found = entries(dir);
    !found.is_empty()
        && found.iter().all(|(path, kind)| {
            if kind.is_dir() {
                natives(path)
            } else {
                kind.is_file() && native_file(name(path))
            }
        })
}

fn digits(text: &str, most: usize) -> bool {
    (1..=most).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

/// Two or three numbers: `1.21`, `26.1.1`.
fn numbers(text: &str) -> bool {
    (2..=3).contains(&text.split('.').count()) && text.split('.').all(|n| digits(n, 2))
}

/// `1.x` and, from 2026, the year.
fn release(text: &str) -> bool {
    numbers(text)
        && text
            .split('.')
            .next()
            .is_some_and(|first| first == "1" || first.parse::<u8>().is_ok_and(|year| year >= 26))
}

/// Whether Mojang names versions like this: releases, their pre-releases and
/// release candidates, weekly snapshots, old alphas and betas. Jokes, custom and
/// loader versions do not count.
pub(super) fn version_id(id: &str) -> bool {
    let preview = [
        "-pre",
        "-rc",
        "-pre-",
        "-rc-",
        "-snapshot-",
        " Pre-Release ",
    ]
    .iter()
    .any(|marker| {
        id.split_once(marker)
            .is_some_and(|(base, number)| release(base) && digits(number, 2))
    });
    let weekly = matches!(
        id.as_bytes(),
        [a, b, b'w', c, d, e]
            if [a, b, c, d].iter().all(|n| n.is_ascii_digit()) && e.is_ascii_lowercase()
    );
    let old = id.strip_prefix(['a', 'b']).is_some_and(|rest| {
        let (rest, build) = rest.split_once('_').unwrap_or((rest, "0"));
        let suffix = |text: &str| {
            text.trim_end_matches(|c: char| c.is_ascii_lowercase())
                .len()
        };
        let build = &build[..suffix(build)];
        let rest = &rest[..suffix(rest)];
        rest.starts_with("1.") && numbers(rest) && digits(build, 2)
    });
    release(id) || preview || weekly || old
}

/// An asset index named as Mojang names them.
pub(super) fn index_id(id: &str) -> bool {
    id == "legacy" || id == "pre-1.6" || digits(id, 3) || version_id(id)
}

/// Objects are named by their content: any other file there is not one.
pub(super) fn object(path: &Path, hash: &str) -> bool {
    sha1_file(path).is_ok_and(|actual| actual.eq_ignore_ascii_case(hash))
}

fn hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(super) fn asset_index(path: &Path) -> bool {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|index| {
            index["objects"].as_object().is_some_and(|objects| {
                objects.values().all(|object| {
                    object["hash"].as_str().is_some_and(|hash| hex(hash, 40))
                        && object["size"].is_u64()
                })
            })
        })
}

pub(super) fn profile(profile: &Profile) -> bool {
    let (minecraft, release) = (&profile.minecraft, &profile.release);
    let id = profile.json["id"].as_str().unwrap_or_default();
    // The name the loader itself gives the profile
    let named = match profile.loader {
        loader @ ("fabric" | "quilt") => id == format!("{loader}-loader-{release}-{minecraft}"),
        // `1.6.4-Forge9.11.1.1345`, `1.20.1-forge-47.4.32`
        "forge" => id
            .strip_prefix(&format!("{minecraft}-"))
            .and_then(|rest| rest.strip_prefix(['f', 'F'])?.strip_prefix("orge"))
            .is_some_and(|rest| rest.contains(release.as_str())),
        _ => {
            id == format!("neoforge-{release}")
                || release
                    .strip_prefix(&format!("{minecraft}-"))
                    .is_some_and(|forge| id == format!("{minecraft}-forge-{forge}"))
        }
    };
    named
        && version_id(minecraft)
        && profile.json["inheritsFrom"] == minecraft.as_str()
        && profile.json["mainClass"].is_string()
        && profile.json["libraries"].is_array()
}

/// A name the launcher gives to the directory of a runtime.
fn component(name: &str) -> bool {
    let major = |rest: &str| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    name == "jre-legacy"
        || name.starts_with("java-runtime-")
        || ["adoptium-java-", "openjdk-"]
            .iter()
            .any(|prefix| name.strip_prefix(prefix).is_some_and(major))
}

/// A runtime that was installed completely.
pub(super) fn runtime(dir: &Path) -> bool {
    let component = name(dir);
    // A runtime of Mojang always has the list of its files
    let listed = !(component == "jre-legacy" || component.starts_with("java-runtime-"))
        || dir.join(".manifest.json").is_file();
    self::component(component)
        && listed
        && dir
            .join(crate::core::java::runtime_version_file())
            .is_file()
        && [
            "bin/java",
            "bin/java.exe",
            "Contents/Home/bin/java",
            "jre.bundle/Contents/Home/bin/java",
        ]
        .iter()
        .any(|file| dir.join(file).is_file())
}

/// The temporary directory in which the NeoForge or Forge installer runs.
pub(super) fn installer(dir: &Path) -> bool {
    name(dir).strip_prefix(".tmp").is_some_and(|random| {
        random.len() == 6 && random.bytes().all(|b| b.is_ascii_alphanumeric())
    }) && (dir.join("fakemc").is_dir()
        || entries(dir).iter().any(|(path, _)| {
            ["neoforge-", "forge-"]
                .iter()
                .any(|loader| name(path).starts_with(loader))
                && name(path).ends_with("-installer.jar")
        }))
}

/// Whether the launcher writes a file of the name `target` there; `parts` is the
/// temporary file, relative to the shared directory of `area`.
pub(super) fn written_here(area: Area, parts: &[Cow<'_, str>], target: Option<&str>) -> bool {
    let Some((_, dirs)) = parts.split_last() else {
        return false;
    };
    let top = dirs.first().map(|p| p.as_ref());
    let named = |check: &dyn Fn(&str) -> bool| target.is_none_or(check);
    match area {
        Area::Versions => match dirs {
            [] => false,
            [id] if id != "modloaders" => {
                named(&|t| t == format!("{id}.json") || t == format!("{id}.jar"))
            }
            _ => top == Some("modloaders") && named(&|t| t.ends_with(".json")),
        },
        Area::Libraries => match top {
            None => target == Some("authlib-injector.jar"),
            Some("natives") => dirs.len() >= 2 && named(&native_file),
            Some("modloaders") => dirs.len() > 2 && named(&|t| maven_file(&dirs[2..], t)),
            Some(_) => dirs.len() >= 3 && named(&|t| maven_file(dirs, t)),
        },
        Area::Assets => match dirs {
            [objects, two] if objects == "objects" => hex(two, 2) && named(&|t| hex(t, 40)),
            [indexes] if indexes == "indexes" => named(&|t| t.ends_with(".json")),
            [configs] if configs == "log_configs" => named(&|t| t.ends_with(".xml")),
            _ => false,
        },
        Area::Runtime => top.is_some_and(component),
    }
}
