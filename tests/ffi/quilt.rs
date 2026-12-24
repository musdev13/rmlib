use super::helpers::*;
use rmlib::ffi::exports::*;
use std::ffi::CString;

#[test]
fn ffi_quilt_install_needs_both_versions() {
    let options = CString::new(r#"{"version_id":"1.20.1"}"#).unwrap();
    assert_eq!(unsafe { rmlib_quilt_install(options.as_ptr()) }, -1);
    assert!(unsafe { take_error() }.unwrap().contains("quilt_version"));
    // Refused before any request
    let options = CString::new(r#"{"version_id":"1.20.1","quilt_version":"../x"}"#).unwrap();
    assert_eq!(unsafe { rmlib_quilt_install(options.as_ptr()) }, -1);
    assert!(
        unsafe { take_error() }
            .unwrap()
            .contains("invalid version identifier")
    );
}

#[test]
fn ffi_quilt_fetch_list_null_errors() {
    assert!(unsafe { rmlib_quilt_fetch_list(std::ptr::null()) }.is_null());
}
