use roxmltree::Document;

use crate::core::version::ErrorType;

pub async fn fetch_list(version_id: &str) -> Result<Vec<String>, ErrorType> {
    let prefix = match extract_neoforge_prefix(version_id) {
        Some(p) => p,
        None => return Ok(Vec::new()),
    };

    let url = if prefix == "47.1." {
        "https://maven.neoforged.net/releases/net/neoforged/forge/maven-metadata.xml"
    } else {
        "https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml"
    }
    .to_string();

    let bytes = musutils::http::get_file(url).await?;

    let response_str = String::from_utf8(bytes)
        .map_err(|e| ErrorType::InvalidData(format!("NeoForge response is not UTF-8: {e}")))?;

    parse_list(
        &response_str,
        if prefix == "47.1." {
            "1.20.1-47.1."
        } else {
            &prefix
        },
    )
}

fn parse_list(response_str: &str, prefix: &str) -> Result<Vec<String>, ErrorType> {
    let doc = Document::parse(response_str)
        .map_err(|e| ErrorType::InvalidData(format!("failed to parse NeoForge XML: {e}")))?;

    Ok(doc
        .descendants()
        .filter(|n| n.has_tag_name("version"))
        .filter_map(|n| n.text())
        .filter(|v| v.starts_with(prefix))
        .map(|v| v.to_string())
        .rev()
        .collect())
}

fn extract_neoforge_prefix(version_id: &str) -> Option<String> {
    let mut parts = version_id
        .strip_prefix("1.")
        .unwrap_or(version_id)
        .split('.');
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    if (minor, patch) == (20, 1) {
        Some("47.1.".into())
    } else {
        Some(format!("{minor}.{patch}."))
    }
}

#[cfg(test)]
mod tests {
    use super::{fetch_list, parse_list};
    use crate::core::version::ErrorType;

    #[test]
    fn parse_list_filters_by_prefix_newest_first() {
        let xml = "<metadata><versions><version>20.1.1</version><version>20.1.2</version>\
                   <version>21.0.1</version></versions></metadata>";
        assert_eq!(parse_list(xml, "20.1.").unwrap(), ["20.1.2", "20.1.1"]);
    }

    #[test]
    fn parse_list_invalid_xml_errors() {
        let err = parse_list("not xml", "20.1.").unwrap_err();
        assert!(matches!(err, ErrorType::InvalidData(_)), "got: {err}");
    }

    #[tokio::test]
    async fn fetch_list_unknown_version_format_returns_empty() {
        assert!(fetch_list("23w45a").await.unwrap().is_empty());
    }
}
