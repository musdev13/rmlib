use musutils;
use sha1::{Digest, Sha1};
use std::fs;
use std::io::Read;
use std::path::Path;

use crate::core::version::ErrorType;

pub async fn download_client_jar(
    version_json: &serde_json::Value,
    version_path: &Path,
    version_id: &str,
    soft: bool,
) -> Result<(), ErrorType> {
    println!(
        "{}: parsing and downloading client jar...",
        musutils::types::Status::Task.as_colored_str()
    );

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

    let jar_path = version_path.join(format!("{}.jar", version_id));

    if soft
        && jar_path.exists()
        && let Ok(mut file) = fs::File::open(&jar_path)
    {
        let mut hasher = Sha1::new();
        let mut buffer = [0; 8192];

        while let Ok(count) = file.read(&mut buffer) {
            if count == 0 {
                break;
            }
            hasher.update(&buffer[..count]);
        }

        let local_sha1 = hasher
            .finalize()
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect::<String>();

        if local_sha1 == client_sha1 {
            println!(
                "{}: client jar already exists and verified via sha1",
                musutils::types::Status::Ok.as_colored_str()
            );
            return Ok(());
        }
    }

    musutils::http::download_to_sha1(client_url, jar_path, client_sha1, 3).await?;
    Ok(())
}
