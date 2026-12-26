//! Loaders that also run the mods of another one.

use super::dto::Version;

pub(crate) const QUILT: &str = "quilt";
/// The projects Fabric API and Quilted Fabric API, which contains the first.
pub(crate) const FABRIC_API: &str = "P7dR8mSH";
pub(crate) const QUILTED_FABRIC_API: &str = "qvIfYCYJ";

/// The loaders whose mods `loader` runs too: Quilt runs those of Fabric.
pub fn fallback_loaders(loader: &str) -> &'static [&'static str] {
    match loader {
        QUILT => &["fabric"],
        _ => &[],
    }
}

/// `loader` and then its [`fallback_loaders`].
pub fn compatible_loaders(loader: &str) -> Vec<String> {
    std::iter::once(loader)
        .chain(fallback_loaders(loader).iter().copied())
        .map(str::to_string)
        .collect()
}

/// The version number without the names of the loaders.
fn release(version: &Version) -> Vec<String> {
    version
        .version_number
        .to_lowercase()
        .replace(QUILT, " ")
        .replace("fabric", " ")
        // Loaders of plugins
        .replace("paper", " ")
        .replace("spigot", " ")
        .replace("bukkit", " ")
        .replace("purpur", " ")
        .replace("folia", " ")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

/// The build for `loader` of the same release as `chosen`, if `versions` has one,
/// else `chosen`. Projects may publish a release once for each loader, under
/// numbers like `1.2+fabric` and `1.2+quilt`.
pub fn prefer_loader<'a>(
    versions: impl IntoIterator<Item = &'a Version>,
    chosen: &'a Version,
    loader: &str,
) -> &'a Version {
    if chosen.supports_loader(loader) {
        return chosen;
    }
    let wanted = release(chosen);
    versions
        .into_iter()
        .find(|v| {
            v.project_id == chosen.project_id && v.supports_loader(loader) && release(v) == wanted
        })
        .unwrap_or(chosen)
}

/// Whether the project ID `installed` does for `wanted` on this loader: on Quilt,
/// Quilted Fabric API is there instead of Fabric API.
pub fn replaces(loader: Option<&str>, installed: &str, wanted: &str) -> bool {
    installed == wanted
        || (loader == Some(QUILT) && installed == QUILTED_FABRIC_API && wanted == FABRIC_API)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quilt_build_of_the_same_release_is_preferred() {
        let version = |number: &str, loader: &str| Version {
            id: format!("{number} {loader}"),
            version_number: number.into(),
            loaders: vec![loader.into()],
            ..Default::default()
        };
        let versions = [
            version("mc1.20.1-1.2-fabric", "fabric"),
            version("mc1.20.1-1.1-quilt", "quilt"),
            version("mc1.20.1-1.2-quilt", "quilt"),
            version("3.0", "fabric"),
            version("3.0", "quilt"),
            version("4.0", "fabric"),
        ];
        let preferred = |at: usize, loader: &str| {
            let found = prefer_loader(&versions, &versions[at], loader);
            versions.iter().position(|v| v.id == found.id).unwrap()
        };
        assert_eq!(preferred(0, "quilt"), 2);
        assert_eq!(preferred(3, "quilt"), 4);
        // An older release is no replacement
        assert_eq!(preferred(5, "quilt"), 5);
        assert_eq!(preferred(0, "fabric"), 0);
        assert_eq!(compatible_loaders("quilt"), ["quilt", "fabric"]);
        assert_eq!(compatible_loaders("fabric"), ["fabric"]);
    }
}
