use std::ffi::CString;

use super::helpers::*;
use rmlib::ffi::exports::*;

#[test]
fn ffi_java_required_reads_java_version() {
    let json =
        CString::new(r#"{"javaVersion":{"component":"java-runtime-gamma","majorVersion":17}}"#)
            .unwrap();
    let out = unsafe { take_string(rmlib_java_required(json.as_ptr())) }.unwrap();
    let out: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(out["component"], "java-runtime-gamma");
    assert_eq!(out["major"], 17);
}

#[test]
fn ffi_java_find_returns_path_or_null() {
    let dir = crate::common::TempDir::new("ffi_java_find");
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    let java = dir.write(&format!("jre-legacy/bin/{exe}"), b"");
    dir.write("jre-legacy/.version", b"8");
    let runtime = CString::new(dir.path().to_str().unwrap()).unwrap();

    let found = CString::new("jre-legacy").unwrap();
    let path = unsafe { take_string(rmlib_java_find(found.as_ptr(), runtime.as_ptr())) };
    assert_eq!(path.map(std::path::PathBuf::from), Some(java));

    let missing = CString::new("java-runtime-delta").unwrap();
    unsafe { clear_error() };
    let path = unsafe { take_string(rmlib_java_find(missing.as_ptr(), runtime.as_ptr())) };
    assert_eq!(path, None);
    assert_eq!(unsafe { take_error() }, None);
}

#[test]
fn ffi_java_find_system_returns_path_or_null() {
    let dir = crate::common::TempDir::new("ffi_java_find_system");
    let java = crate::common::fake_jdk(&dir.join("jdk"), musutils::os::get_arch().as_str());
    let _env = crate::common::JavaHomeGuard::new(&dir.join("jdk"), &dir.join("home"));

    let path = unsafe { take_string(rmlib_java_find_system(99)) };
    assert_eq!(path.map(std::path::PathBuf::from), Some(java));

    unsafe { clear_error() };
    assert_eq!(unsafe { take_string(rmlib_java_find_system(98)) }, None);
    assert_eq!(unsafe { take_error() }, None);
}
