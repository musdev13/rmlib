#![allow(clippy::missing_safety_doc)]

use super::helpers::*;
#[cfg(feature = "core")]
use crate::core::version::install::{InstallEvent, InstallOptions, install_with};

/// The JSON string is freed after the callback returns
pub type RmlibEventCallback =
    Option<unsafe extern "C" fn(event_json: *const c_char, user_data: *mut c_void)>;

// The callback runs on the calling thread (block_on), so passing user_data through is sound
#[cfg(feature = "core")]
pub(super) struct UserData(*mut c_void);
#[cfg(feature = "core")]
unsafe impl Send for UserData {}
#[cfg(feature = "core")]
unsafe impl Sync for UserData {}

#[cfg(feature = "core")]
impl UserData {
    // A method keeps the closure from capturing the raw pointer field alone
    fn ptr(&self) -> *mut c_void {
        self.0
    }
}

#[cfg(feature = "core")]
fn parse_install_options(v: &Value) -> InstallOptions {
    let d = InstallOptions::default();
    InstallOptions {
        version_id: get_str_field(v, "version_id"),
        json_path: get_opt_pathbuf(v, "json_path"),
        versions_path: get_opt_pathbuf(v, "versions_path"),
        libs_path: get_opt_pathbuf(v, "libs_path"),
        assets_path: get_opt_pathbuf(v, "assets_path"),
        soft: get_bool_field(v, "soft", d.soft),
        iclient: get_bool_field(v, "iclient", d.iclient),
        ilibs: get_bool_field(v, "ilibs", d.ilibs),
        iassets: get_bool_field(v, "iassets", d.iassets),
        ijava: get_bool_field(v, "ijava", d.ijava),
        runtime_path: get_opt_pathbuf(v, "runtime_path"),
        alibs: get_u32_field(v, "alibs", d.alibs as u32) as usize,
        aassets: get_u32_field(v, "aassets", d.aassets as u32) as usize,
    }
}

#[cfg(feature = "core")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_version_install(opts_json: *const c_char) -> i32 {
    unsafe { rmlib_version_install_with_progress(opts_json, None, std::ptr::null_mut()) }
}

#[cfg(feature = "core")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_version_install_with_progress(
    opts_json: *const c_char,
    on_event: RmlibEventCallback,
    user_data: *mut c_void,
) -> i32 {
    catch_i32(|| {
        let opts = parse_install_options(&parse_json_arg(opts_json)?);
        block_on(install_with(&opts, emitter(on_event, user_data))).map_err(|e| e.to_string())
    })
}

#[cfg(feature = "core")]
pub(super) fn emitter(
    on_event: RmlibEventCallback,
    user_data: *mut c_void,
) -> impl Fn(InstallEvent) + Send + Sync {
    let user_data = UserData(user_data);
    move |event| {
        let Some(cb) = on_event else { return };
        let Ok(json) = serde_json::to_string(&event) else {
            return;
        };
        let Ok(json) = std::ffi::CString::new(json) else {
            return;
        };
        unsafe { cb(json.as_ptr(), user_data.ptr()) };
    }
}

#[cfg(feature = "core")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_version_install_cancelable(
    opts_json: *const c_char,
    token: *const crate::ffi::exports::RmlibCancellation,
) -> i32 {
    catch_i32(|| {
        let token =
            unsafe { token.as_ref() }.ok_or_else(|| "cancellation token is null".to_string())?;
        let options = parse_install_options(&parse_json_arg(opts_json)?);
        block_on(crate::core::version::install::install_with_cancel(
            &options,
            token,
            |_| {},
        ))
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}
