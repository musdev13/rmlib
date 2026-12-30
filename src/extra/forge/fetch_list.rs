use crate::core::version::ErrorType;
use crate::extra::forge_meta::{MAVEN_URL, Release, check_supported, list_url, parse_list};

/// Forge versions for a Minecraft version, newest first. An error for one before 1.6.
pub async fn fetch_list(version_id: &str) -> Result<Vec<String>, ErrorType> {
    let list = releases(MAVEN_URL, version_id).await?;
    Ok(list.into_iter().map(|release| release.version).collect())
}

pub(super) async fn releases(maven_url: &str, version_id: &str) -> Result<Vec<Release>, ErrorType> {
    check_supported(version_id)?;
    let bytes = musutils::http::get_file(list_url(maven_url)).await?;
    let xml = String::from_utf8(bytes)
        .map_err(|e| ErrorType::InvalidData(format!("Forge response is not UTF-8: {e}")))?;
    parse_list(&xml, version_id)
}

#[cfg(test)]
mod tests {
    use super::fetch_list;
    use crate::core::version::ErrorType;

    #[tokio::test]
    async fn an_unsupported_version_is_refused_before_the_request() {
        let err = fetch_list("1.5.2").await.unwrap_err();
        assert!(matches!(err, ErrorType::InvalidData(_)), "got: {err}");
    }
}
