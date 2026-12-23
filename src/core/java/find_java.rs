use std::path::{Path, PathBuf};

use super::runtime_dir::{VERSION_FILE, component_dir};

pub fn find_java(component: &str, runtime_path: &Path) -> Option<PathBuf> {
    let dir = component_dir(runtime_path, component)?;
    if !dir.join(VERSION_FILE).is_file() {
        return None;
    }
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    // macOS builds keep Java inside a bundle
    [
        dir.join("bin").join(exe),
        dir.join("jre.bundle/Contents/Home/bin").join(exe),
        dir.join("Contents/Home/bin").join(exe),
    ]
    .into_iter()
    .find(|p| p.is_file())
}
