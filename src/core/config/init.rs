pub fn init(force: bool) -> Result<(), musutils::fs::config::ConfigError> {
    super::Paths::init(force)
}
