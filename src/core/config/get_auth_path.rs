use super::paths::Paths;

pub fn get_auth_path() -> Result<String, musutils::fs::config::ConfigError> {
    Ok(Paths::load()?.auth)
}
