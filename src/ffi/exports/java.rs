#![allow(clippy::missing_safety_doc)]

use super::helpers::*;
use super::install::{RmlibEventCallback, emitter};
use crate::core::java::{
    JavaProvider, JavaRequirement, available_java, find_java, find_system_java, install_java,
    install_java_for_version, install_java_runtime_with_provider, remove_java_runtime,
    required_java, verify_java_with_provider,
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

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_java_list(runtime_path: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let runtime_path = unsafe { opt_cstr_to_string(runtime_path) }?.map(PathBuf::from);
        let runtime_path = runtime_path_or_config(runtime_path)?;
        json_out(&available_java(&runtime_path))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_java_remove(opts_json: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let options = parse_json_arg(opts_json)?;
        let runtime_path = runtime_path_or_config(get_opt_pathbuf(&options, "runtime_path"))?;
        let name = get_str_field(&options, "name");
        let version = get_str_field(&options, "version");
        let removed = remove_java_runtime(name.as_deref(), version.as_deref(), &runtime_path)?;
        json_out(&removed)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_java_verify(
    opts_json: *const c_char,
    on_event: RmlibEventCallback,
    user_data: *mut c_void,
) -> *mut c_char {
    catch_cstr(|| {
        let options = parse_json_arg(opts_json)?;
        let name = get_str_field(&options, "name").ok_or("missing name")?;
        let runtime_path = runtime_path_or_config(get_opt_pathbuf(&options, "runtime_path"))?;
        let repair = get_bool_field(&options, "repair", false);
        let major = options
            .get("major")
            .and_then(|value| value.as_u64())
            .map(|value| value as u32);
        let provider = match get_str_field(&options, "provider")
            .as_deref()
            .unwrap_or("mojang")
        {
            "mojang" => JavaProvider::Mojang,
            "adoptium" => JavaProvider::Adoptium,
            "openjdk" => JavaProvider::OpenJdk,
            value => return Err(format!("unknown Java provider: {value}")),
        };
        let emit = emitter(on_event, user_data);
        let report = block_on(verify_java_with_provider(
            &name,
            &runtime_path,
            repair,
            major,
            provider,
            emit,
        ))
        .map_err(|error| error.to_string())?;
        json_out(&report)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_java_install_runtime(
    opts_json: *const c_char,
    on_event: RmlibEventCallback,
    user_data: *mut c_void,
) -> *mut c_char {
    catch_cstr(|| {
        let options = parse_json_arg(opts_json)?;
        let component = get_str_field(&options, "component").ok_or("missing component")?;
        let known_major = crate::core::java::component_major(&component).unwrap_or(8);
        let major = get_u32_field(&options, "major", known_major);
        let provider = match get_str_field(&options, "provider")
            .as_deref()
            .unwrap_or("mojang")
        {
            "mojang" => JavaProvider::Mojang,
            "adoptium" => JavaProvider::Adoptium,
            "openjdk" => JavaProvider::OpenJdk,
            value => return Err(format!("unknown Java provider: {value}")),
        };
        let runtime_path = runtime_path_or_config(get_opt_pathbuf(&options, "runtime_path"))?;
        let emit = emitter(on_event, user_data);
        let result = block_on(install_java_runtime_with_provider(
            &component,
            major,
            provider,
            &runtime_path,
            emit,
        ))
        .map_err(|error| error.to_string())?;
        json_out(&result)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_java_install_for_version(
    opts_json: *const c_char,
    on_event: RmlibEventCallback,
    user_data: *mut c_void,
) -> *mut c_char {
    catch_cstr(|| {
        let options = parse_json_arg(opts_json)?;
        let fetch = get_bool_field(&options, "fetch", false);
        let version_json = if fetch {
            let version_id = get_str_field(&options, "version_id")
                .ok_or("missing version_id when fetch is true")?;
            let source = block_on(crate::core::version::get_version_json(version_id))
                .map_err(|error| error.to_string())?;
            serde_json::from_str(&source).map_err(|error| error.to_string())?
        } else {
            options
                .get("version_json")
                .cloned()
                .ok_or("provide version_json or set fetch=true with version_id")?
        };
        let provider = match get_str_field(&options, "provider")
            .as_deref()
            .unwrap_or("mojang")
        {
            "mojang" => JavaProvider::Mojang,
            "adoptium" => JavaProvider::Adoptium,
            "openjdk" => JavaProvider::OpenJdk,
            value => return Err(format!("unknown Java provider: {value}")),
        };
        let runtime_path = runtime_path_or_config(get_opt_pathbuf(&options, "runtime_path"))?;
        let emit = emitter(on_event, user_data);
        let result = block_on(install_java_for_version(
            &version_json,
            provider,
            &runtime_path,
            emit,
        ))
        .map_err(|error| error.to_string())?;
        json_out(&result)
    })
}
