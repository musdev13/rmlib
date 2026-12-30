//! What instances and servers have in common for NeoForge: its versions and its installer.

use roxmltree::Document;

use crate::core::version::ErrorType;

pub(crate) const MAVEN_URL: &str = "https://maven.neoforged.net/releases";

/// Where the versions for `version_id` are listed, and what they begin with. `None`
/// for a version without such: a snapshot.
pub(crate) fn list_url(maven_url: &str, version_id: &str) -> Option<(String, String)> {
    let prefix = version_prefix(version_id)?;
    let artifact = artifact(&prefix);
    let url = format!("{maven_url}/net/neoforged/{artifact}/maven-metadata.xml");
    Some((url, prefix))
}

/// The versions that begin with `prefix`, newest first.
pub(crate) fn parse_list(response_str: &str, prefix: &str) -> Result<Vec<String>, ErrorType> {
    let doc = Document::parse(response_str)
        .map_err(|e| ErrorType::InvalidData(format!("failed to parse NeoForge XML: {e}")))?;

    Ok(doc
        .descendants()
        .filter(|n| n.has_tag_name("version"))
        .filter_map(|n| n.text())
        // `+snapshot-1`: made for a snapshot of Minecraft, not for the release
        .filter(|v| v.starts_with(prefix) && !v.contains('+'))
        .map(|v| v.to_string())
        .rev()
        .collect())
}

/// `21.1.` for 1.21.1, `26.4.1.` for 26.4.1 and `26.4.0.` for 26.4.
fn version_prefix(version_id: &str) -> Option<String> {
    if version_id == "1.20.1" {
        return Some(FORGE_NAMED.into());
    }
    let old = version_id.strip_prefix("1.");
    let mut numbers = Vec::new();
    for part in old.unwrap_or(version_id).split('.') {
        numbers.push(part.parse::<u32>().ok()?);
    }
    match (old.is_some(), &numbers[..]) {
        (true, [minor]) => Some(format!("{minor}.0.")),
        (true, [minor, patch]) => Some(format!("{minor}.{patch}.")),
        (false, [year, drop]) => Some(format!("{year}.{drop}.0.")),
        (false, [year, drop, patch]) => Some(format!("{year}.{drop}.{patch}.")),
        _ => None,
    }
}

/// NeoForge for 1.20.1 still has the names of Forge.
const FORGE_NAMED: &str = "1.20.1-47.1.";

pub(crate) fn is_forge_named(neoforge_version: &str) -> bool {
    neoforge_version.starts_with(FORGE_NAMED)
}

pub(crate) fn artifact(neoforge_version: &str) -> &'static str {
    if is_forge_named(neoforge_version) {
        "forge"
    } else {
        "neoforge"
    }
}

pub(crate) fn installer_url(maven_url: &str, neoforge_version: &str) -> String {
    let artifact = artifact(neoforge_version);
    format!(
        "{maven_url}/net/neoforged/{artifact}/{neoforge_version}/{artifact}-{neoforge_version}-installer.jar"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_belong_to_one_minecraft_version() {
        for (version, prefix) in [
            ("1.20.1", Some("1.20.1-47.1.")),
            ("1.21", Some("21.0.")),
            ("1.21.1", Some("21.1.")),
            ("26.4", Some("26.4.0.")),
            ("26.4.1", Some("26.4.1.")),
            ("23w45a", None),
            ("26", None),
        ] {
            assert_eq!(version_prefix(version).as_deref(), prefix, "{version}");
        }
        assert_eq!(
            list_url("M", "1.20.1").unwrap().0,
            "M/net/neoforged/forge/maven-metadata.xml"
        );
        assert_eq!(
            installer_url("M", "21.1.200"),
            "M/net/neoforged/neoforge/21.1.200/neoforge-21.1.200-installer.jar"
        );
    }

    #[test]
    fn parse_list_filters_by_prefix_newest_first() {
        let xml = "<metadata><versions><version>20.1.1</version><version>20.1.2</version>\
                   <version>20.1.3+snapshot-1</version><version>21.0.1</version></versions></metadata>";
        assert_eq!(parse_list(xml, "20.1.").unwrap(), ["20.1.2", "20.1.1"]);
    }

    #[test]
    fn parse_list_invalid_xml_errors() {
        let err = parse_list("not xml", "20.1.").unwrap_err();
        assert!(matches!(err, ErrorType::InvalidData(_)), "got: {err}");
    }
}
