#![allow(clippy::missing_safety_doc)]

use super::helpers::*;
use super::install::{RmlibEventCallback, emitter};
use crate::core::java::{
    JavaRequirement, find_java, find_system_java, install_java, required_java,
};

fn runtime_path_or_config(path: Option<PathBuf>) -> Result<PathBuf, String> {
    match path {
        Some(path) => Ok(musutils::fs::expand(path)),
        None => crate::core::config::Paths::load()
            .map(|p| p.runtime_pathbuf())
            .map_err(|e| e.to_string()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_java_required(version_json: *const c_char) -> *mut c_char {
    catch_cstr(|| json_out(&required_java(&parse_json_arg(version_json)?)))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_java_install(
    opts_json: *const c_char,
    on_event: RmlibEventCallback,
    user_data: *mut c_void,
) -> i32 {
    catch_i32(|| {
        let v = parse_json_arg(opts_json)?;
        let req = JavaRequirement {
            component: get_str_field(&v, "component").ok_or("missing component")?,
            major: get_u32_field(&v, "major", 8),
        };
        let runtime_path = runtime_path_or_config(get_opt_pathbuf(&v, "runtime_path"))?;
        let soft = get_bool_field(&v, "soft", true);
        let max_concurrent = get_u32_field(&v, "max_concurrent", 150) as usize;
        let emit = emitter(on_event, user_data);
        block_on(install_java(
            &req,
            &runtime_path,
            soft,
            max_concurrent,
            emit,
        ))
        .map(|_| ())
        .map_err(|e| e.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_java_find(
    component: *const c_char,
    runtime_path: *const c_char,
) -> *mut c_char {
    catch_cstr(|| {
        let component = unsafe { cstr_to_string(component) }?;
        let runtime_path = unsafe { opt_cstr_to_string(runtime_path) }?.map(PathBuf::from);
        let java = find_java(&component, &runtime_path_or_config(runtime_path)?);
        Ok(java.map_or(std::ptr::null_mut(), |p| {
            string_to_c(p.to_string_lossy().into_owned())
        }))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn rmlib_java_find_system(major: u32) -> *mut c_char {
    catch_cstr(|| {
        Ok(find_system_java(major).map_or(std::ptr::null_mut(), |p| {
            string_to_c(p.to_string_lossy().into_owned())
        }))
    })
}
