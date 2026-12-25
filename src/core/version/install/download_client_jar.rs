use std::path::Path;

use crate::core::disk::check_space;
use crate::core::version::ErrorType;

pub async fn download_client_jar(
    version_json: &serde_json::Value,
    version_path: &Path,
    version_id: &str,
    soft: bool,
) -> Result<(), ErrorType> {
    let missing = |field: &str| ErrorType::InvalidData(format!("missing or invalid '{field}'"));

    let client = version_json
        .get("downloads")
        .and_then(|d| d.get("client"))
        .ok_or_else(|| missing("downloads.client"))?;

    let client_sha1 = client
        .get("sha1")
        .and_then(|v| v.as_str())
        .ok_or_else(|| missing("downloads.client.sha1"))?
        .to_string();

    let client_url = client
        .get("url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| missing("downloads.client.url"))?
        .to_string();

    if !crate::core::safe_name(version_id) {
        return Err(ErrorType::InvalidData("invalid version id".into()));
    }
    let jar_path = version_path.join(format!("{version_id}.jar"));
    if soft && super::cached(&jar_path, Some(&client_sha1)).await {
        return Ok(());
    }
    check_space(version_path, client["size"].as_u64().unwrap_or(0))?;
    crate::core::download::to_file(client_url, jar_path, Some(client_sha1)).await?;
    Ok(())
}
