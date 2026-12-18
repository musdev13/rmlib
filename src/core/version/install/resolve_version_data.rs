use std::fs;
use std::path::PathBuf;

use crate::core::version;
use crate::core::version::{ErrorType, with_path};
use musutils;

pub async fn resolve_version_data(
    version_id: Option<String>,
    json_path: Option<PathBuf>,
) -> Result<(String, String), ErrorType> {
    if let Some(version_id) = version_id {
        println!(
            "{}: fetching `{}`...",
            musutils::types::Status::Task.as_colored_str(),
            version_id
        );
        let json_str = version::get_version_json(version_id.clone()).await?;
        return Ok((version_id, json_str));
    }

    let Some(path) = json_path else {
        return Err(ErrorType::NoSource);
    };

    let full_path = musutils::fs::tilda_desir(path);
    let json_str = fs::read_to_string(&full_path).map_err(with_path(&full_path))?;
    let parsed_json: serde_json::Value = serde_json::from_str(&json_str)?;

    let extracted_id = parsed_json
        .get("id")
        .and_then(|id| id.as_str())
        .ok_or_else(|| ErrorType::InvalidData("missing `id` field in local json".into()))?
        .to_string();

    Ok((extracted_id, json_str))
}
