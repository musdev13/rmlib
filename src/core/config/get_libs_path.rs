use super::paths::Paths;

pub fn get_libs_path() -> Result<String, musutils::fs::config::ConfigError> {
    Ok(Paths::load()?.libs)
}
