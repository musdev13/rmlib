use serde_json::Value;

use crate::core::version::ErrorType;

pub async fn fetch_list(version_id: &str) -> Result<Vec<String>, ErrorType> {
    let url = format!(
        "https://meta.fabricmc.net/v2/versions/loader/{}",
        version_id
    );

    let response_str = musutils::http::get_json_str(url).await?;

    parse_list(&response_str)
}

fn parse_list(response_str: &str) -> Result<Vec<String>, ErrorType> {
    let response: Value = serde_json::from_str(response_str)?;

    let items = response
        .as_array()
        .ok_or_else(|| ErrorType::InvalidData("expected JSON array from Fabric API".to_string()))?;

    Ok(items
        .iter()
        .filter_map(|item| item["loader"]["version"].as_str().map(|s| s.to_string()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::parse_list;
    use crate::core::version::ErrorType;

    #[test]
    fn parse_list_collects_loader_versions() {
        let json = r#"[{"loader":{"version":"0.15.1"}},{"loader":{"version":"0.15.0"}},{}]"#;
        assert_eq!(parse_list(json).unwrap(), ["0.15.1", "0.15.0"]);
    }

    #[test]
    fn parse_list_empty_array_returns_empty() {
        assert!(parse_list("[]").unwrap().is_empty());
    }

    #[test]
    fn parse_list_not_an_array_errors() {
        let err = parse_list(r#"{"error":"no such version"}"#).unwrap_err();
        assert!(matches!(err, ErrorType::InvalidData(_)), "got: {err}");
    }
}
