use std::ffi::{CStr, CString};
use std::os::raw::c_char;

use super::helpers::*;
use crate::common::{HomeGuard, TempDir};
use rmlib::ffi::exports::*;

type JsonExport = unsafe extern "C" fn(*const c_char) -> *mut c_char;

fn error_of(export: JsonExport, json: &str) -> String {
    let json = CString::new(json).unwrap();
    unsafe { clear_error() };
    assert!(unsafe { export(json.as_ptr()) }.is_null());
    unsafe { take_error() }.expect("last_error")
}

#[test]
fn ffi_ely_skins_reject_bad_options_before_any_request() {
    let home = TempDir::new("ffi_ely_skins");
    let _guard = HomeGuard::new(home.path());
    let exports: [JsonExport; 12] = [
        rmlib_ely_session_import,
        rmlib_ely_session_set,
        rmlib_ely_whoami,
        rmlib_ely_skins_list,
        rmlib_ely_skins_mine,
        rmlib_ely_skins_stored,
        rmlib_ely_skins_download,
        rmlib_ely_skins_upload,
        rmlib_ely_skins_edit,
        rmlib_ely_skins_delete,
        rmlib_ely_skins_apply,
        rmlib_ely_skins_takeoff,
    ];
    for export in exports {
        assert!(error_of(export, "not json").contains("invalid json"));
        unsafe { clear_error() };
        assert!(unsafe { export(std::ptr::null()) }.is_null());
        assert!(unsafe { take_error() }.is_some());
    }
    for export in [
        rmlib_ely_skins_download as JsonExport,
        rmlib_ely_skins_edit,
        rmlib_ely_skins_delete,
        rmlib_ely_skins_apply,
    ] {
        assert!(error_of(export, "{}").contains("missing id"));
        assert!(error_of(export, r#"{"id":"x"}"#).contains("invalid id"));
    }
    assert!(error_of(rmlib_ely_session_set, "{}").contains("missing cookie"));
    assert!(error_of(rmlib_ely_whoami, r#"{"cookie":"a b"}"#).contains("identity"));
    assert!(error_of(rmlib_ely_skins_list, r#"{"sort":"x"}"#).contains("invalid options"));
}

#[test]
fn ffi_ely_session_logout_removes_the_saved_session() {
    let home = TempDir::new("ffi_ely_logout");
    let file = home.write("ely-site.json", br#"{"identity":"k"}"#);
    let json = serde_json::json!({"auth_path": home.path()}).to_string();
    let json = CString::new(json).unwrap();
    assert_eq!(unsafe { rmlib_ely_session_logout(json.as_ptr()) }, 0);
    assert!(!file.exists());
    assert_eq!(unsafe { rmlib_ely_session_logout(json.as_ptr()) }, 0);
    let bad: &CStr = c"nope";
    assert_eq!(unsafe { rmlib_ely_session_logout(bad.as_ptr()) }, -1);
}
