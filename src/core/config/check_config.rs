use musutils::fs::config::{Config, ConfigError};

use super::paths::{APP_NAME, FILE_NAME};

pub fn check_config() -> Result<(), ConfigError> {
    let cfg = Config::load(APP_NAME, FILE_NAME)?;
    cfg.get_as::<String>("versions_path")?;
    cfg.get_as::<String>("libs_path")?;
    cfg.get_as::<String>("assets_path")?;
    cfg.get_as::<String>("auth_path")?;
    // Optional: configs made before these keys existed stay valid
    for key in ["runtime_path", "instances_path", "servers_path"] {
        match cfg.get_as::<String>(key) {
            Ok(_) | Err(ConfigError::KeyNotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
