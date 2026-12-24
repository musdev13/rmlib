#![allow(clippy::missing_safety_doc)]
use super::helpers::*;
use crate::extra::resman::shaders as sh;
use std::ffi::c_int;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_shaders_scan(game_path: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let p = unsafe { cstr_to_string(game_path) }?;
        json_out(&sh::scan(&musutils::fs::expand(&p)).map_err(|e| e.to_string())?)
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_shaders_scan_dir(dir: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let p = unsafe { cstr_to_string(dir) }?;
        json_out(&sh::scan_dir(&musutils::fs::expand(&p)).map_err(|e| e.to_string())?)
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_shaders_info(path: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let p = unsafe { cstr_to_string(path) }?;
        json_out(&sh::info_from_path(&musutils::fs::expand(&p)).map_err(|e| e.to_string())?)
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_shaders_info_priority(
    path: *const c_char,
    priority: *const c_char,
    skip: c_int,
) -> *mut c_char {
    catch_cstr(|| {
        let p = unsafe { cstr_to_string(path) }?;
        let pr = unsafe { opt_cstr_to_string(priority) }?
            .map(|s| sh::Priority::parse(&s).map_err(|e| e.to_string()))
            .transpose()?
            .unwrap_or_default();
        let fallback = if skip != 0 {
            sh::FallbackPolicy::Skip
        } else {
            Default::default()
        };
        match block_on(sh::info_priority(&musutils::fs::expand(&p), &pr, &fallback))
            .map_err(|e| e.to_string())?
        {
            Some(i) => json_out(&i),
            None => Err("skipped by fallback policy".to_string()),
        }
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_shaders_toggle(path: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let p = unsafe { cstr_to_string(path) }?;
        let (p, e) = sh::toggle(&musutils::fs::expand(&p)).map_err(|e| e.to_string())?;
        json_out(&serde_json::json!({"path":p,"enabled":e}))
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_shaders_scan_priority_dir(
    dir: *const c_char,
    priority: *const c_char,
    skip: c_int,
) -> *mut c_char {
    catch_cstr(|| {
        let d = unsafe { cstr_to_string(dir) }?;
        let p = unsafe { opt_cstr_to_string(priority) }?
            .map(|s| sh::Priority::parse(&s).map_err(|e| e.to_string()))
            .transpose()?
            .unwrap_or_default();
        let f = if skip != 0 {
            sh::FallbackPolicy::Skip
        } else {
            Default::default()
        };
        let v = block_on(sh::scan_priority_dir(&musutils::fs::expand(&d), &p, &f))
            .map_err(|e| e.to_string())?;
        json_out(&v)
    })
}
