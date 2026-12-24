use super::helpers::*;
use crate::common::TempDir;
use rmlib::ffi::exports::*;
use std::{ffi::CString, fs};
#[test]
fn ffi_shader_scan_info_toggle() {
    let root = TempDir::new("ffi_shader");
    let dir = root.join("shaderpacks");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("x.zip");
    fs::write(&path, b"shader").unwrap();
    let d = CString::new(dir.to_string_lossy().to_string()).unwrap();
    let out = unsafe { take_string(rmlib_resman_shaders_scan_dir(d.as_ptr())) }.unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&out)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let p = CString::new(path.to_string_lossy().to_string()).unwrap();
    let out = unsafe { take_string(rmlib_resman_shaders_info(p.as_ptr())) }.unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&out).unwrap()["size"],
        6
    );
    let game = root.join("game");
    fs::create_dir_all(game.join("shaderpacks")).unwrap();
    fs::write(game.join("shaderpacks").join("game.zip"), b"g").unwrap();
    let gp = CString::new(game.to_string_lossy().to_string()).unwrap();
    let out = unsafe { take_string(rmlib_resman_shaders_scan(gp.as_ptr())) }.unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&out)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let local = CString::new("local").unwrap();
    let out = unsafe {
        take_string(rmlib_resman_shaders_scan_priority_dir(
            d.as_ptr(),
            local.as_ptr(),
            0,
        ))
    }
    .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&out)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let out = unsafe {
        take_string(rmlib_resman_shaders_info_priority(
            p.as_ptr(),
            local.as_ptr(),
            0,
        ))
    }
    .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&out).unwrap()["filename"],
        "x.zip"
    );
    let out = unsafe { take_string(rmlib_resman_shaders_toggle(p.as_ptr())) }.unwrap();
    assert!(
        serde_json::from_str::<serde_json::Value>(&out).unwrap()["path"]
            .as_str()
            .unwrap()
            .ends_with("x.zip.disabled")
    );
}
