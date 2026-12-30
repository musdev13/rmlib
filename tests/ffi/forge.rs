use super::helpers::*;
use rmlib::ffi::exports::*;
use std::ffi::CString;

#[test]
fn ffi_forge_refuses_versions_before_1_6() {
    let id = CString::new("1.5.2").unwrap();
    assert!(unsafe { take_string(rmlib_forge_fetch_list(id.as_ptr())) }.is_none());
    let error = unsafe { take_error() }.unwrap();
    assert!(error.contains("1.6 and newer"), "{error}");
}

#[test]
fn ffi_forge_install_needs_a_version() {
    let opts = CString::new(r#"{"version_id":"1.20.1"}"#).unwrap();
    assert_eq!(unsafe { rmlib_forge_install(opts.as_ptr()) }, -1);
    let error = unsafe { take_error() }.unwrap();
    assert_eq!(error, "missing forge_version");
}
