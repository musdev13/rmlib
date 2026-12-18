use crate::core;
use crate::core::version::ErrorType;

pub async fn get_version_json(version_id: String) -> Result<String, ErrorType> {
    let url = core::version::get_version_json_url(version_id).await?;
    Ok(musutils::http::get_json_str(url).await?)
}
