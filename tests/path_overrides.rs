//! Its own binary: path overrides are state of the whole process.

#![cfg(feature = "core")]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{HomeGuard, TempDir};
use rmlib::core::config::{
    PathOverrides, Paths, configured_instances_path, configured_servers_path, get_instances_path,
    get_runtime_path, get_servers_path, path_overrides, set_path_overrides,
};

/// Removes the overrides even if the test fails.
struct Reset;

impl Drop for Reset {
    fn drop(&mut self) {
        set_path_overrides(PathOverrides::default());
    }
}

#[test]
fn overrides_apply_to_reads_and_leave_paths_json_alone() {
    let tmp = TempDir::new("overrides");
    let _home = HomeGuard::new(tmp.path());
    let _reset = Reset;
    let file = musutils::fs::config::config_path("rml", "paths.json");
    Paths::init(false).unwrap();
    let before = fs::read(&file).unwrap();
    assert_eq!(path_overrides(), PathOverrides::default());

    // Absolute on every system
    let at = |name: &str| tmp.join("o").join(name).to_string_lossy().into_owned();
    let overrides = PathOverrides {
        versions: Some(at("versions").into()),
        libs: Some(at("libs").into()),
        assets: Some(at("assets").into()),
        auth: Some(at("auth").into()),
        runtime: Some("~/runtime".into()),
        instances: Some(at("instances").into()),
        servers: Some(at("servers").into()),
    };
    set_path_overrides(overrides.clone());
    assert_eq!(path_overrides(), overrides);
    let paths = Paths::load().unwrap();
    assert_eq!(paths.versions_pathbuf(), Path::new(&at("versions")));
    assert_eq!(paths.libs_pathbuf(), Path::new(&at("libs")));
    assert_eq!(paths.assets_pathbuf(), Path::new(&at("assets")));
    assert_eq!(paths.auth_pathbuf(), Path::new(&at("auth")));
    assert_eq!(paths.runtime_pathbuf(), tmp.join("runtime"));
    assert_eq!(get_instances_path().unwrap(), at("instances"));
    assert_eq!(get_servers_path().unwrap(), at("servers"));

    // What is configured stays readable
    assert_eq!(Paths::configured().unwrap().versions, "~/rml/versions");
    assert_eq!(configured_instances_path().unwrap(), "~/rml/instances");
    assert_eq!(configured_servers_path().unwrap(), "~/rml/servers");
    assert_eq!(fs::read(&file).unwrap(), before);

    // A broken file does not bring back the default runtime
    fs::write(&file, "{").unwrap();
    assert_eq!(PathBuf::from(get_runtime_path()), Path::new("~/runtime"));

    set_path_overrides(PathOverrides::default());
    fs::write(&file, &before).unwrap();
    assert_eq!(get_instances_path().unwrap(), "~/rml/instances");
    assert_eq!(Paths::load().unwrap().versions, "~/rml/versions");
}
