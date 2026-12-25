use crate::core::version::ErrorType;
use crate::extra::neoforge_meta::{MAVEN_URL, list_url, parse_list};

pub async fn fetch_list(version_id: &str) -> Result<Vec<String>, ErrorType> {
    let Some((url, prefix)) = list_url(MAVEN_URL, version_id) else {
        return Ok(Vec::new());
    };
    let bytes = musutils::http::get_file(url).await?;

    let response_str = String::from_utf8(bytes)
        .map_err(|e| ErrorType::InvalidData(format!("NeoForge response is not UTF-8: {e}")))?;

    parse_list(&response_str, &prefix)
}

#[cfg(test)]
mod tests {
    use super::fetch_list;

    #[tokio::test]
    async fn fetch_list_unknown_version_format_returns_empty() {
        assert!(fetch_list("23w45a").await.unwrap().is_empty());
    }
}
