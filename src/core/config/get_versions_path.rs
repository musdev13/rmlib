use super::paths::Paths;

pub fn get_versions_path() -> Result<String, musutils::fs::config::ConfigError> {
    Ok(Paths::load()?.versions)
}
