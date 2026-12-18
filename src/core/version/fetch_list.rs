use serde_json::Value;

use crate::core::version::ErrorType;

pub async fn fetch_list() -> Result<Vec<Value>, ErrorType> {
    let url = "https://launchermeta.mojang.com/mc/game/version_manifest.json";

    let response_str = musutils::http::get_json_str(url.to_string()).await?;
    let response: Value = serde_json::from_str(&response_str)?;

    response["versions"]
        .as_array()
        .cloned()
        .ok_or_else(|| ErrorType::InvalidData("missing 'versions' array in manifest".into()))
}
