use super::META;
use crate::core::version::ErrorType;

pub async fn fetch_list(version_id: &str) -> Result<Vec<String>, ErrorType> {
    META.fetch_list(version_id).await
}

#[cfg(test)]
mod tests {
    use super::META;
    use crate::core::version::ErrorType;

    #[test]
    fn parse_list_collects_loader_versions() {
        let json = r#"[{"loader":{"version":"0.15.1"}},{"loader":{"version":"0.15.0"}},{}]"#;
        assert_eq!(META.parse_list(json).unwrap(), ["0.15.1", "0.15.0"]);
    }

    #[test]
    fn parse_list_empty_array_returns_empty() {
        assert!(META.parse_list("[]").unwrap().is_empty());
    }

    #[test]
    fn parse_list_not_an_array_errors() {
        let err = META
            .parse_list(r#"{"error":"no such version"}"#)
            .unwrap_err();
        assert!(matches!(err, ErrorType::InvalidData(_)), "got: {err}");
    }
}
