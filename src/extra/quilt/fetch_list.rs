use musutils::http::HttpError;

use super::META;
use crate::core::version::ErrorType;

/// Quilt Loader versions for a Minecraft version, newest first. A version that
/// Quilt does not know has none.
pub async fn fetch_list(version_id: &str) -> Result<Vec<String>, ErrorType> {
    let mut list = match META.fetch_list(version_id).await {
        Err(ErrorType::Http(HttpError::Status(404))) => Vec::new(),
        other => other?,
    };
    // The server gives them in no order
    newest_first(&mut list);
    Ok(list)
}

/// The newest stable version of a [`fetch_list`], or the newest one if all are betas.
pub fn latest(releases: &[String]) -> Option<&String> {
    releases
        .iter()
        .find(|v| !v.contains('-'))
        .or_else(|| releases.first())
}

fn newest_first(list: &mut [String]) {
    list.sort_by_cached_key(|v| std::cmp::Reverse(order(v)));
}

/// `0.20.0-beta.9`: the numbers, then whether it is stable, then the beta.
fn order(version: &str) -> (Vec<u64>, bool, String, u64) {
    let (core, preview) = version.split_once('-').unwrap_or((version, ""));
    let numbers = core.split('.').map(|n| n.parse().unwrap_or(0)).collect();
    let (kind, number) = preview.split_once('.').unwrap_or((preview, ""));
    let number = number.parse().unwrap_or(0);
    (numbers, preview.is_empty(), kind.to_string(), number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_sorted_newest_first() {
        // Made shorter; the order is that of the server
        let json = r#"[
            {"loader":{"maven":"org.quiltmc:quilt-loader:0.20.0-beta.9","version":"0.20.0-beta.9","build":9}},
            {"loader":{"version":"0.20.0-beta.10"}}, {"loader":{"version":"0.18.4-pre.2"}},
            {"loader":{"version":"0.31.0-beta.7"}}, {"loader":{"version":"0.20.0"}},
            {"loader":{"version":"0.30.2"}}, {"loader":{"version":"0.18.10"}},
            {"loader":{"version":"0.18.4"}}, {}]"#;
        let mut list = META.parse_list(json).unwrap();
        newest_first(&mut list);
        assert_eq!(
            list,
            [
                "0.31.0-beta.7",
                "0.30.2",
                "0.20.0",
                "0.20.0-beta.10",
                "0.20.0-beta.9",
                "0.18.10",
                "0.18.4",
                "0.18.4-pre.2"
            ]
        );
        assert_eq!(latest(&list).unwrap(), "0.30.2");
        assert_eq!(latest(&list[3..5]).unwrap(), "0.20.0-beta.10");
        assert!(latest(&[]).is_none());
    }
}
