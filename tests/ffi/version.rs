use super::helpers::*;
use rmlib::ffi::exports::*;
use std::ffi::CString;

#[test]
fn ffi_sort_by_type_release() {
    let input = r#"[{"id":"a","type":"release"},{"id":"b","type":"snapshot"}]"#;
    let json = CString::new(input).unwrap();
    let s = unsafe { take_string(rmlib_version_sort_by_type(json.as_ptr(), 0)) }.unwrap();
    let v: serde_json::Value = serde_json::from_str(&s).unwrap();
    let arr = v.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["id"], "a");
}

#[test]
fn ffi_sort_by_type_invalid_type_returns_null() {
    unsafe { clear_error() };
    let input = CString::new("[]").unwrap();
    let ptr = unsafe { rmlib_version_sort_by_type(input.as_ptr(), 42) };
    assert!(ptr.is_null());
    let err = unsafe { take_error() }.expect("expected error");
    assert!(err.contains("invalid VersionType"));
}

#[test]
fn ffi_sort_by_type_invalid_json_returns_null() {
    unsafe { clear_error() };
    let input = CString::new("not json").unwrap();
    let ptr = unsafe { rmlib_version_sort_by_type(input.as_ptr(), 0) };
    assert!(ptr.is_null());
    let err = unsafe { take_error() }.expect("expected error");
    assert!(err.contains("invalid json"));
}

#[test]
fn ffi_strip_version_keeps_id() {
    let input = r#"[{"id":"a","type":"release","url":"u"}]"#;
    let json = CString::new(input).unwrap();
    let s = unsafe {
        take_string(rmlib_version_strip_version(
            json.as_ptr(),
            true,
            false,
            false,
            false,
            false,
        ))
    }
    .unwrap();
    let v: serde_json::Value = serde_json::from_str(&s).unwrap();
    assert_eq!(v[0], serde_json::json!({"id": "a"}));
}

#[test]
fn ffi_strip_version_keeps_all() {
    let input = r#"[{"id":"a","type":"release","url":"u","releaseTime":"r","time":"t"}]"#;
    let json = CString::new(input).unwrap();
    let s = unsafe {
        take_string(rmlib_version_strip_version(
            json.as_ptr(),
            true,
            true,
            true,
            true,
            true,
        ))
    }
    .unwrap();
    let v: serde_json::Value = serde_json::from_str(&s).unwrap();
    assert_eq!(v[0]["id"], "a");
    assert_eq!(v[0]["type"], "release");
    assert_eq!(v[0]["url"], "u");
}

#[test]
fn ffi_version_install_without_source_errors() {
    let dir = crate::common::TempDir::new("ffi_install_no_source");
    let opts = serde_json::json!({
        "versions_path": dir.join("versions"),
        "libs_path": dir.join("libs"),
        "assets_path": dir.join("assets"),
        "iclient": false,
        "ilibs": false,
        "iassets": false,
    })
    .to_string();
    let opts = CString::new(opts).unwrap();

    unsafe { clear_error() };
    assert_eq!(unsafe { rmlib_version_install(opts.as_ptr()) }, -1);
    let err = unsafe { take_error() }.expect("expected error");
    assert!(
        err.contains("neither version_id nor json_path"),
        "got: {err}"
    );
}

#[test]
fn ffi_version_verify_requires_paths() {
    unsafe { clear_error() };
    let opts = CString::new(r#"{"version_id":"1.20.1"}"#).unwrap();
    let ptr = unsafe { rmlib_version_verify_installation(opts.as_ptr()) };
    assert!(ptr.is_null());
    let error = unsafe { take_error() }.expect("expected error");
    assert!(error.contains("missing versions_path"), "got: {error}");
}

unsafe extern "C" fn collect_event(
    event_json: *const std::os::raw::c_char,
    user_data: *mut std::ffi::c_void,
) {
    let events = unsafe { &mut *(user_data as *mut Vec<String>) };
    let json = unsafe { std::ffi::CStr::from_ptr(event_json) };
    events.push(json.to_string_lossy().into_owned());
}

#[test]
fn ffi_version_install_with_progress_reports_stages() {
    let dir = crate::common::TempDir::new("ffi_install_events");
    let json_path = dir.write("1.20.1.json", br#"{"id":"1.20.1","mainClass":"Main"}"#);
    let opts = serde_json::json!({
        "json_path": json_path,
        "versions_path": dir.join("versions"),
        "libs_path": dir.join("libs"),
        "assets_path": dir.join("assets"),
        "iclient": false,
        "iassets": false,
        "ijava": false,
    })
    .to_string();
    let opts = CString::new(opts).unwrap();

    let mut events: Vec<String> = Vec::new();
    let rc = unsafe {
        rmlib_version_install_with_progress(
            opts.as_ptr(),
            Some(collect_event),
            &mut events as *mut Vec<String> as *mut std::ffi::c_void,
        )
    };
    assert_eq!(rc, 0);
    assert_eq!(
        events,
        vec![
            r#"{"type":"stage","stage":"resolve"}"#,
            r#"{"type":"stage","stage":"libraries"}"#,
            r#"{"type":"stage","stage":"natives"}"#,
        ]
    );
}

#[test]
fn ffi_version_install_with_progress_null_callback_ok() {
    let dir = crate::common::TempDir::new("ffi_install_null_cb");
    let json_path = dir.write("1.20.1.json", br#"{"id":"1.20.1","mainClass":"Main"}"#);
    let opts = serde_json::json!({
        "json_path": json_path,
        "versions_path": dir.join("versions"),
        "libs_path": dir.join("libs"),
        "assets_path": dir.join("assets"),
        "iclient": false,
        "ilibs": false,
        "iassets": false,
        "ijava": false,
    })
    .to_string();
    let opts = CString::new(opts).unwrap();
    let rc =
        unsafe { rmlib_version_install_with_progress(opts.as_ptr(), None, std::ptr::null_mut()) };
    assert_eq!(rc, 0);
    assert!(
        dir.join("versions")
            .join("1.20.1")
            .join("1.20.1.json")
            .is_file()
    );
}
