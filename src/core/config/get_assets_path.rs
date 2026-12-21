use super::paths::Paths;

pub fn get_assets_path() -> Result<String, musutils::fs::config::ConfigError> {
    Ok(Paths::load()?.assets)
}
