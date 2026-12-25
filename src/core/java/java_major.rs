use std::path::Path;

use serde_json::Value;

use super::required_java;
use crate::core::version::{ErrorType, get_version_json, with_path};

/// The Java major version that `version_id` runs on: read from its JSON in
/// `versions` if it is installed, else from the JSON fetched from Mojang.
pub async fn java_major(versions: &Path, version_id: &str) -> Result<u32, ErrorType> {
    major_with(versions, version_id, get_version_json).await
}

async fn major_with<F, R>(versions: &Path, version_id: &str, fetch: F) -> Result<u32, ErrorType>
where
    F: Fn(String) -> R,
    R: Future<Output = Result<String, ErrorType>>,
{
    let mut id = version_id.to_string();
    // A profile without its own requirement takes the one it inherits
    for _ in 0..8 {
        if !crate::core::safe_name(&id) || id == ".." {
            return Err(ErrorType::InvalidData(format!(
                "{id:?} is not the name of a version"
            )));
        }
        let path = versions.join(&id).join(format!("{id}.json"));
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => fetch(id.clone()).await?,
            Err(e) => return Err(with_path(&path)(e)),
        };
        let json: Value = serde_json::from_str(&text)?;
        match json["inheritsFrom"].as_str() {
            Some(parent) if json.get("javaVersion").is_none() => id = parent.to_string(),
            _ => return Ok(required_java(&json).major),
        }
    }
    Err(ErrorType::InvalidData(format!(
        "{version_id} inherits from too many versions"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn java_major_reads_the_installed_json_else_fetches() {
        let tmp = tempfile::tempdir().unwrap();
        let write = |id: &str, text: &str| {
            std::fs::create_dir_all(tmp.path().join(id)).unwrap();
            std::fs::write(tmp.path().join(id).join(format!("{id}.json")), text).unwrap();
        };
        write("new", r#"{"javaVersion":{"majorVersion":21}}"#);
        write("old", "{}");
        write("child", r#"{"inheritsFrom":"new"}"#);
        write("orphan", r#"{"inheritsFrom":"remote"}"#);
        write("loop", r#"{"inheritsFrom":"loop"}"#);
        write("broken", "{");
        let fetch = async |id: String| match id.as_str() {
            "remote" => Ok(r#"{"javaVersion":{"majorVersion":17}}"#.to_string()),
            _ => Err(ErrorType::NotFound(id)),
        };
        for (id, major) in [
            ("new", 21),
            ("old", 8),
            ("child", 21),
            ("orphan", 17),
            ("remote", 17),
        ] {
            assert_eq!(major_with(tmp.path(), id, fetch).await.unwrap(), major);
        }
        for id in ["missing", "loop", "broken", "..", "a/b"] {
            assert!(major_with(tmp.path(), id, fetch).await.is_err(), "{id}");
        }
    }
}
