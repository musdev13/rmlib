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

#[test]
fn ffi_java_list_returns_managed_runtime_json() {
    let dir = crate::common::TempDir::new("ffi_java_list");
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    dir.write(&format!("java-runtime-gamma/bin/{exe}"), b"");
    dir.write("java-runtime-gamma/.version", b"21.0.1");
    let runtime = CString::new(dir.path().to_str().unwrap()).unwrap();

    let output = unsafe { take_string(rmlib_java_list(runtime.as_ptr())) }.unwrap();
    let output: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert!(
        output
            .as_array()
            .unwrap()
            .iter()
            .any(|java| { java["name"] == "java-runtime-gamma" && java["kind"] == "managed" })
    );
}

#[test]
fn ffi_java_remove_accepts_exact_runtime_version() {
    let dir = crate::common::TempDir::new("ffi_java_remove");
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    dir.write(&format!("java-runtime-gamma/bin/{exe}"), b"");
    dir.write("java-runtime-gamma/.version", b"21.0.1");
    dir.write("java-runtime-gamma/release", b"JAVA_VERSION=\"21.0.1\"\n");
    let opts = CString::new(
        serde_json::json!({
            "version": "21.0.1",
            "runtime_path": dir.path(),
        })
        .to_string(),
    )
    .unwrap();

    let output = unsafe { take_string(rmlib_java_remove(opts.as_ptr())) }.unwrap();
    let output: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(output["name"], "java-runtime-gamma");
    assert!(!dir.path().join("java-runtime-gamma").exists());
}

#[test]
fn ffi_java_install_runtime_takes_the_major_from_the_component() {
    let dir = crate::common::TempDir::new("ffi_java_major");
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    dir.write(&format!("java-runtime-delta/bin/{exe}"), b"");
    dir.write("java-runtime-delta/.version", b"21.0.1");
    dir.write("java-runtime-delta/release", b"JAVA_VERSION=\"21.0.1\"\n");
    let install = |major: Option<u32>| {
        let opts = serde_json::json!({
            "component": "java-runtime-delta",
            "major": major,
            "runtime_path": dir.path(),
        });
        let opts = CString::new(opts.to_string()).unwrap();
        unsafe {
            take_string(rmlib_java_install_runtime(
                opts.as_ptr(),
                None,
                std::ptr::null_mut(),
            ))
        }
    };

    let output: serde_json::Value = serde_json::from_str(&install(None).unwrap()).unwrap();
    assert_eq!(output["already_installed"], true);
    assert_eq!(install(Some(17)), None);
}
