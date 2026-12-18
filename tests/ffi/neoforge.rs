use super::helpers::*;
use rmlib::ffi::exports::*;
use std::ffi::CString;

#[test]
fn ffi_neoforge_fetch_list_unknown_version_format_returns_empty_array() {
    let id = CString::new("23w45a").unwrap();
    let s = unsafe { take_string(rmlib_neoforge_fetch_list(id.as_ptr())) }.unwrap();
    assert_eq!(s, "[]");
}
