use super::paths::Paths;

pub fn get_runtime_path() -> String {
    Paths::load().expect("failed to load paths config").runtime
}
