//! What instances and servers have in common for Forge: its versions and its installer.

use std::cmp::Reverse;

use roxmltree::Document;

use crate::core::version::ErrorType;

pub(crate) const MAVEN_URL: &str = "https://maven.minecraftforge.net";
const DIRECTORY: &str = "net/minecraftforge/forge";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Release {
    /// `10.13.4.1614`, as in modpacks.
    pub version: String,
    /// `1.7.10-10.13.4.1614-1.7.10`, as in the names of files.
    pub full: String,
}

pub(crate) fn list_url(maven_url: &str) -> String {
    format!("{maven_url}/{DIRECTORY}/maven-metadata.xml")
}

pub(crate) fn installer_url(maven_url: &str, full: &str) -> String {
    format!("{maven_url}/{DIRECTORY}/{full}/forge-{full}-installer.jar")
}

pub(crate) fn numbers(version: &str) -> Vec<u32> {
    let numbers = version.split('-').next().unwrap_or(version).split('.');
    numbers.map(|n| n.parse().unwrap_or(0)).collect()
}

/// The first versions have no installer, or one that needs files Forge no longer serves.
pub(crate) fn check_supported(version_id: &str) -> Result<(), ErrorType> {
    let minor = version_id.strip_prefix("1.").map(|rest| {
        let end = rest.find(|c: char| !c.is_ascii_digit());
        rest[..end.unwrap_or(rest.len())].parse::<u32>()
    });
    match minor {
        Some(Ok(0..=5)) => Err(ErrorType::InvalidData(format!(
            "Forge can be installed for Minecraft 1.6 and newer, not for {version_id}"
        ))),
        _ => Ok(()),
    }
}

/// The versions for `version_id`, newest first.
pub(crate) fn parse_list(xml: &str, version_id: &str) -> Result<Vec<Release>, ErrorType> {
    let doc = Document::parse(xml)
        .map_err(|e| ErrorType::InvalidData(format!("failed to parse Forge XML: {e}")))?;
    // Forge writes 1.7.10-pre4 as 1.7.10_pre4
    let prefix = format!("{}-", version_id.replace('-', "_"));
    let mut list: Vec<Release> = doc
        .descendants()
        .filter(|n| n.has_tag_name("version"))
        .filter_map(|n| n.text())
        .filter_map(|full| {
            let version = full.strip_prefix(&prefix)?.split('-').next()?;
            Some(Release {
                version: version.to_string(),
                full: full.to_string(),
            })
        })
        .filter(|release| crate::core::safe_name(&release.full))
        .collect();
    // The file has them in no order
    list.sort_by_cached_key(|release| Reverse(numbers(&release.version)));
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_sorted_and_belong_to_one_minecraft_version() {
        let xml = "<metadata><versioning><versions>\
            <version>1.21-51.0.33</version><version>1.20.1-47.4.5</version>\
            <version>1.20.1-47.4.4</version><version>1.20.1-47.4.10</version>\
            <version>1.7.10-10.13.4.1614-1.7.10</version><version>1.7.10-10.13.0.1150</version>\
            <version>1.7.10_pre4-10.12.2.1149-prerelease</version>\
            <version>1.12.2-14.23.4.2720-4627</version><version>1.12.2-../../x</version>\
            </versions></versioning></metadata>";
        let names = |id: &str| {
            let list = parse_list(xml, id).unwrap().into_iter();
            list.map(|r| r.version).collect::<Vec<_>>()
        };
        assert_eq!(names("1.20.1"), ["47.4.10", "47.4.5", "47.4.4"]);
        assert_eq!(names("1.21"), ["51.0.33"]);
        assert_eq!(names("1.7.10"), ["10.13.4.1614", "10.13.0.1150"]);
        assert_eq!(names("1.7.10-pre4"), ["10.12.2.1149"]);
        assert_eq!(names("1.12.2"), ["14.23.4.2720"]);
        assert!(names("1.2").is_empty() && names("23w45a").is_empty());
        assert_eq!(
            parse_list(xml, "1.7.10").unwrap()[0].full,
            "1.7.10-10.13.4.1614-1.7.10"
        );
        let err = parse_list("not xml", "1.21").unwrap_err();
        assert!(matches!(err, ErrorType::InvalidData(_)), "got: {err}");
    }

    #[test]
    fn names_of_files() {
        assert_eq!(
            installer_url("M", "1.20.1-47.4.10"),
            "M/net/minecraftforge/forge/1.20.1-47.4.10/forge-1.20.1-47.4.10-installer.jar"
        );
        assert_eq!(
            list_url("M"),
            "M/net/minecraftforge/forge/maven-metadata.xml"
        );
    }

    #[test]
    fn versions_before_1_6_are_refused() {
        for id in ["1.0", "1.2.5", "1.5", "1.5.2", "1.5.2-pre1"] {
            let error = check_supported(id).unwrap_err().to_string();
            assert!(error.contains(id) && error.contains("1.6"), "{error}");
        }
        for id in [
            "1.6", "1.6.1", "1.10.2", "1.12.2", "1.21.11", "26.4.1", "23w45a",
        ] {
            assert!(check_supported(id).is_ok(), "{id}");
        }
    }
}
