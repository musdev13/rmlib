//! What mods declare about themselves and others, as far as it can be read.

use std::collections::BTreeSet;
use std::io::{Read, Seek};

use serde_json::Value;

use super::conflicts::Wanted;
use crate::extra::instances::Loader;
use crate::extra::resman::archive::read_entry;

#[derive(Default)]
pub(super) struct Declared {
    /// The mods of the file and what they stand in for, with their versions.
    pub mods: Vec<(String, Option<String>)>,
    pub relations: Vec<Relation>,
    pub nested: Vec<String>,
}

pub(super) struct Relation {
    pub id: String,
    pub wanted: Wanted,
    /// Of the file it is from: Quilt reads those of Fabric too.
    pub rules: Loader,
    /// `wanted` are the versions that do not work.
    pub breaks: bool,
}

pub(super) fn read<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    loader: Loader,
) -> Option<Declared> {
    let mut json = |name: &str| parse(&read_entry(zip, name)?);
    if loader == Loader::NeoForge {
        return Some(neoforge(zip));
    }
    if loader == Loader::Quilt
        && let Some(found) = json("quilt.mod.json")
    {
        if found["minecraft"]["environment"] == "dedicated_server" {
            return None;
        }
        return quilt(&found["quilt_loader"]);
    }
    fabric(&json("fabric.mod.json")?)
}

fn parse(json: &[u8]) -> Option<Value> {
    let json = json.strip_prefix(b"\xef\xbb\xbf").unwrap_or(json);
    // Fabric accepts line breaks inside of texts
    let json = String::from_utf8_lossy(json).replace(|c: char| c < ' ', " ");
    serde_json::from_str(&json).ok()
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn nested(jars: &Value, key: &str) -> Vec<String> {
    let jars = jars.as_array().into_iter().flatten();
    let paths = jars.filter_map(|jar| text(jar).or_else(|| text(&jar[key])));
    // Repeated ones would be read again and again at every depth
    paths.collect::<BTreeSet<_>>().into_iter().collect()
}

fn fabric(json: &Value) -> Option<Declared> {
    // The game would not load it
    if text(&json["environment"]).is_some_and(|side| side.eq_ignore_ascii_case("server")) {
        return None;
    }
    let version = text(&json["version"]);
    let provided = json["provides"].as_array().into_iter().flatten();
    let mut found = Declared {
        mods: std::iter::once(&json["id"])
            .chain(provided)
            .filter_map(|id| Some((text(id)?, version.clone())))
            .collect(),
        nested: nested(&json["jars"], "file"),
        ..Default::default()
    };
    for (key, breaks) in [("depends", false), ("breaks", true)] {
        for (id, ranges) in json[key].as_object().into_iter().flatten() {
            let wanted = match ranges {
                Value::Array(ranges) => ranges.iter().map(text).collect(),
                one => text(one).map(|one| vec![one]),
            };
            if let Some(ranges) = wanted {
                found.relations.push(Relation {
                    id: id.clone(),
                    wanted: Wanted::Any(ranges.into_iter().map(Wanted::Range).collect()),
                    rules: Loader::Fabric,
                    breaks,
                });
            }
        }
    }
    Some(found)
}

/// Ids may have the Maven group before them.
fn quilt_id(value: &Value) -> Option<String> {
    let id = value.as_str().or_else(|| value["id"].as_str())?;
    Some(id.rsplit(':').next().unwrap_or(id).to_string())
}

fn quilt_ranges(versions: &Value) -> Option<Wanted> {
    let all = |list: &Vec<Value>| list.iter().map(quilt_ranges).collect::<Option<Vec<_>>>();
    match versions {
        Value::Null => Some(Wanted::Range("*".into())),
        Value::String(range) => Some(Wanted::Range(range.clone())),
        Value::Array(list) => Some(Wanted::Any(all(list)?)),
        Value::Object(map) => match (map.get("any"), map.get("all")) {
            (Some(Value::Array(list)), _) => Some(Wanted::Any(all(list)?)),
            (None, Some(Value::Array(list))) => Some(Wanted::All(all(list)?)),
            _ => None,
        },
        _ => None,
    }
}

fn quilt(loader: &Value) -> Option<Declared> {
    let version = text(&loader["version"]);
    let mut found = Declared {
        mods: vec![(quilt_id(&loader["id"])?, version.clone())],
        nested: nested(&loader["jars"], "file"),
        ..Default::default()
    };
    for provided in loader["provides"].as_array().into_iter().flatten() {
        if let Some(id) = quilt_id(provided) {
            let own = text(&provided["version"]);
            found.mods.push((id, own.or_else(|| version.clone())));
        }
    }
    for (key, breaks) in [("depends", false), ("breaks", true)] {
        for other in loader[key].as_array().into_iter().flatten() {
            // A list inside means one of its mods, `unless` an exception: both are rare
            if let Some(id) = quilt_id(other)
                && other.get("unless").is_none()
                && let Some(wanted) = quilt_ranges(&other["versions"])
            {
                found.relations.push(Relation {
                    id,
                    wanted,
                    rules: Loader::Quilt,
                    breaks,
                });
            }
        }
    }
    Some(found)
}

fn neoforge<R: Read + Seek>(zip: &mut zip::ZipArchive<R>) -> Declared {
    let mut found = Declared::default();
    if let Some(jars) = read_entry(zip, "META-INF/jarjar/metadata.json").and_then(|j| parse(&j)) {
        found.nested = nested(&jars["jars"], "path");
    }
    let toml = ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"]
        .into_iter()
        .find_map(|name| read_entry(zip, name))
        .and_then(|toml| toml::from_str(&String::from_utf8_lossy(&toml)).ok());
    // Some files only carry others
    let Some(toml): Option<toml::Value> = toml else {
        return found;
    };
    let manifest = read_entry(zip, "META-INF/MANIFEST.MF").unwrap_or_default();
    let jar_version = String::from_utf8_lossy(&manifest)
        .lines()
        .find_map(|line| line.strip_prefix("Implementation-Version:"))
        .map(|version| version.trim().to_string());
    let string = |table: &toml::Value, key: &str| {
        let value = table.get(key)?.as_str()?;
        Some(value.to_string())
    };
    let mods = toml.get("mods").and_then(|mods| mods.as_array());
    for own in mods.into_iter().flatten() {
        let version = match string(own, "version") {
            Some(version) if version == "${file.jarVersion}" => jar_version.clone(),
            version => version,
        };
        // What other placeholders stand for is not known
        let version = version.filter(|version| !version.contains('$'));
        found
            .mods
            .extend(string(own, "modId").map(|id| (id, version)));
    }
    for (id, _) in &found.mods {
        let dependencies = toml.get("dependencies").and_then(|all| all.get(id));
        for other in dependencies
            .and_then(|d| d.as_array())
            .into_iter()
            .flatten()
        {
            let kind = string(other, "type").unwrap_or_default().to_lowercase();
            let server = string(other, "side").is_some_and(|s| s.eq_ignore_ascii_case("server"));
            let Some(id) = string(other, "modId").filter(|_| !server && kind != "discouraged")
            else {
                continue;
            };
            let breaks = kind == "incompatible";
            let range = string(other, "versionRange");
            found.relations.push(Relation {
                id,
                wanted: Wanted::Range(range.unwrap_or_else(|| "(,)".into())),
                rules: Loader::NeoForge,
                breaks,
            });
        }
    }
    found
}
