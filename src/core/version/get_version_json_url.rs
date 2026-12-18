use crate::core;
use crate::core::version::ErrorType;

pub async fn get_version_json_url(version_id: String) -> Result<String, ErrorType> {
    let versions = core::version::fetch_list().await?;

    let version_element = versions
        .iter()
        .find(|v| {
            v.get("id")
                .and_then(|id| id.as_str())
                .map(|id_str| id_str == version_id)
                .unwrap_or(false)
        })
        .ok_or_else(|| ErrorType::NotFound(version_id.clone()))?;

    let url_value = musutils::fs::config::get_value(version_element, "url").ok_or_else(|| {
        ErrorType::InvalidData(format!("missing 'url' for version '{version_id}'"))
    })?;

    musutils::fs::config::parse_value_as(&url_value).ok_or_else(|| {
        ErrorType::InvalidData(format!("'url' of version '{version_id}' is not a string"))
    })
}
