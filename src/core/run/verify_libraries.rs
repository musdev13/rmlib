use super::{
    check_rules,
    dto::{LaunchContext, ResolvedLibrary},
    get_library_group_artifact,
};
use serde_json::Value;
use std::path::Path;

pub(crate) struct Artifact<'a> {
    pub path: String,
    pub url: String,
    pub sha1: Option<String>,
    pub size: Option<u64>,
    pub key: String,
    pub native: bool,
    pub excludes: Vec<&'a str>,
}

fn matches_native(classifier: &str, ctx: &LaunchContext) -> bool {
    let mut parts = classifier.split('-').skip(1);
    let os = parts.next().unwrap_or("");
    if os != ctx.my_os && !(ctx.my_os == "osx" && mac_alias(os)) {
        return false;
    }
    match parts.next() {
        Some("arm64" | "aarch64") => ctx.my_arch == "arm64",
        Some("arm" | "arm32") => ctx.my_arch == "arm32",
        Some("x86" | "32" | "i386" | "i686") => ctx.my_arch == "32",
        Some("x86_64" | "amd64" | "64" | "x64") => ctx.my_arch == "64",
        _ => true,
    }
}
fn mac_alias(os: &str) -> bool {
    matches!(os, "macos" | "macosx")
}

pub(crate) fn artifacts<'a>(
    json: &'a Value,
    ctx: &LaunchContext,
) -> std::io::Result<Vec<Artifact<'a>>> {
    let mut out = Vec::new();
    for lib in json["libraries"].as_array().into_iter().flatten() {
        if lib["rules"]
            .as_array()
            .is_some_and(|r| !check_rules(r, ctx))
        {
            continue;
        }
        let Some(name) = lib["name"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let explicit = name.split(':').nth(3);
        let classifier = lib["natives"][&ctx.my_os]
            .as_str()
            .map(|s| s.replace("${arch}", &ctx.my_arch));
        let mut add =
            |item: &Value, kind: Option<&str>, fallback: Option<&str>| -> std::io::Result<()> {
                let native = kind.is_some_and(|k| k.starts_with("natives-"));
                if native && !matches_native(kind.unwrap_or_default(), ctx) {
                    return Ok(());
                }
                let path = item["path"]
                    .as_str()
                    .map(String::from)
                    .or_else(|| crate::core::types::build_maven_path(name, fallback))
                    .ok_or_else(|| std::io::Error::other("invalid Maven coordinate"))?;
                if !crate::core::safe_relative(&path) {
                    return Err(std::io::Error::other("invalid library path"));
                }
                let base = lib["url"]
                    .as_str()
                    .unwrap_or("https://libraries.minecraft.net");
                let url = item["url"]
                    .as_str()
                    .filter(|s| lib.get("downloads").is_some() && !s.is_empty())
                    .map(String::from)
                    .unwrap_or_else(|| format!("{}/{}", base.trim_end_matches('/'), path));
                let mut key = get_library_group_artifact(name);
                if let Some(k) = kind {
                    key.push(':');
                    key.push_str(k);
                }
                let excludes = lib["extract"]["exclude"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                out.push(Artifact {
                    path,
                    url,
                    key,
                    native,
                    excludes,
                    sha1: item["sha1"].as_str().map(String::from),
                    size: item["size"].as_u64(),
                });
                Ok(())
            };
        if let Some(d) = lib.get("downloads") {
            if let Some(a) = d.get("artifact") {
                add(a, explicit, None)?
            }
            if let Some(c) = classifier.as_deref()
                && let Some(a) = d["classifiers"].get(c)
            {
                add(a, Some(c), Some(c))?
            }
        } else if lib.get("natives").is_none() || classifier.is_some() {
            add(
                lib,
                classifier.as_deref().or(explicit),
                classifier.as_deref(),
            )?
        }
    }
    Ok(out)
}
pub fn verify_libraries(
    json: &Value,
    libs: &Path,
    ctx: &LaunchContext,
) -> std::io::Result<Vec<ResolvedLibrary>> {
    Ok(artifacts(json, ctx)?
        .into_iter()
        .filter_map(|a| {
            let path = libs.join(a.path);
            path.is_file()
                .then_some(ResolvedLibrary { key: a.key, path })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dual_artifact() {
        let ctx = LaunchContext {
            my_os: "linux".into(),
            my_arch: "64".into(),
            placeholders: Default::default(),
        };
        let mut json = serde_json::json!({"libraries":[{"name":"x:y:1.32.0","natives":{"linux":"natives-linux"},"downloads":{"artifact":{"path":"main.jar"},"classifiers":{"natives-linux":{"path":"native.jar"}}}}]});
        let items = artifacts(&json, &ctx).unwrap();
        assert_eq!(items.len(), 2);
        assert_ne!(items[0].key, items[1].key);
        assert!(!items[0].native && items[1].native);
        json["libraries"][0]["downloads"]["artifact"]["path"] = "../bad".into();
        assert!(artifacts(&json, &ctx).is_err());
    }
}
