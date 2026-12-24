#![allow(clippy::missing_safety_doc)]

use super::helpers::*;

use crate::extra::resman::mods;

fn parse_priority(s: Option<String>) -> Result<mods::Priority, String> {
    match s {
        Some(p) => mods::Priority::parse(&p).map_err(|e| e.to_string()),
        None => Ok(mods::Priority::default()),
    }
}

fn parse_fallback(json: Option<String>) -> Result<mods::FallbackPolicy, String> {
    let Some(raw) = json else {
        return Ok(mods::FallbackPolicy::default());
    };
    let v: Value = serde_json::from_str(&raw).map_err(|e| format!("invalid fallback json: {e}"))?;
    let policy = v
        .get("policy")
        .and_then(|p| p.as_str())
        .unwrap_or("placeholder");
    match policy {
        "placeholder" => Ok(mods::FallbackPolicy::Placeholder),
        "skip" => Ok(mods::FallbackPolicy::Skip),
        "fields" => {
            let fields: Vec<mods::Field> = v
                .get("fields")
                .and_then(|f| f.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str())
                        .filter_map(|s| mods::Field::parse(s).ok())
                        .collect()
                })
                .unwrap_or_default();
            Ok(mods::FallbackPolicy::Fields(fields))
        }
        other => Err(format!("unknown fallback policy {other:?}")),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_scan(game_path: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let gp = unsafe { cstr_to_string(game_path) }?;
        let list = mods::scan(&musutils::fs::expand(&gp)).map_err(|e| e.to_string())?;
        json_out(&list)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_scan_dir(dir: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let d = unsafe { cstr_to_string(dir) }?;
        let list = mods::scan_dir(&musutils::fs::expand(&d)).map_err(|e| e.to_string())?;
        json_out(&list)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_lock_create(
    mods_dir: *const c_char,
    lock_path: *const c_char,
) -> i32 {
    catch_i32(|| {
        let dir = unsafe { cstr_to_string(mods_dir) }?;
        let path = unsafe { cstr_to_string(lock_path) }?;
        let lock = mods::create_lock(&musutils::fs::expand(&dir)).map_err(|e| e.to_string())?;
        mods::save_lock(&musutils::fs::expand(&path), &lock).map_err(|e| e.to_string())?;
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_lock_verify(
    mods_dir: *const c_char,
    lock_path: *const c_char,
) -> *mut c_char {
    catch_cstr(|| {
        let dir = unsafe { cstr_to_string(mods_dir) }?;
        let path = unsafe { cstr_to_string(lock_path) }?;
        let lock = mods::load_lock(&musutils::fs::expand(&path)).map_err(|e| e.to_string())?;
        let report =
            mods::verify_lock(&musutils::fs::expand(&dir), &lock).map_err(|e| e.to_string())?;
        json_out(&report)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_scan_priority(
    game_path: *const c_char,
    priority: *const c_char,
    fallback_json: *const c_char,
) -> *mut c_char {
    catch_cstr(|| {
        let gp = unsafe { cstr_to_string(game_path) }?;
        let pr = parse_priority(unsafe { opt_cstr_to_string(priority) }?)?;
        let fb = parse_fallback(unsafe { opt_cstr_to_string(fallback_json) }?)?;
        let list = block_on(mods::scan_priority(&musutils::fs::expand(&gp), &pr, &fb))
            .map_err(|e| e.to_string())?;
        json_out(&list)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_scan_priority_dir(
    dir: *const c_char,
    priority: *const c_char,
    fallback_json: *const c_char,
) -> *mut c_char {
    catch_cstr(|| {
        let d = unsafe { cstr_to_string(dir) }?;
        let pr = parse_priority(unsafe { opt_cstr_to_string(priority) }?)?;
        let fb = parse_fallback(unsafe { opt_cstr_to_string(fallback_json) }?)?;
        let list = block_on(mods::scan_priority_dir(&musutils::fs::expand(&d), &pr, &fb))
            .map_err(|e| e.to_string())?;
        json_out(&list)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_info(path: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let p = unsafe { cstr_to_string(path) }?;
        let info = mods::info_from_file(&musutils::fs::expand(&p)).map_err(|e| e.to_string())?;
        json_out(&info)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_info_priority(
    path: *const c_char,
    priority: *const c_char,
    fallback_json: *const c_char,
) -> *mut c_char {
    catch_cstr(|| {
        let p = unsafe { cstr_to_string(path) }?;
        let pr = parse_priority(unsafe { opt_cstr_to_string(priority) }?)?;
        let fb = parse_fallback(unsafe { opt_cstr_to_string(fallback_json) }?)?;
        match block_on(mods::info_priority(&musutils::fs::expand(&p), &pr, &fb))
            .map_err(|e| e.to_string())?
        {
            Some(info) => json_out(&info),
            None => Err("skipped by fallback policy".to_string()),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_by_id(
    dir: *const c_char,
    id: *const c_char,
) -> *mut c_char {
    catch_cstr(|| {
        let d = unsafe { cstr_to_string(dir) }?;
        let i = unsafe { cstr_to_string(id) }?;
        match mods::info_by_id(&musutils::fs::expand(&d), &i).map_err(|e| e.to_string())? {
            Some(info) => json_out(&info),
            None => Err(format!("mod not found: {i}")),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_fields(
    path: *const c_char,
    fields: *const c_char,
) -> *mut c_char {
    catch_cstr(|| {
        let p = unsafe { cstr_to_string(path) }?;
        let f = unsafe { cstr_to_string(fields) }?;
        let list = mods::parse_fields(&f).map_err(|e| e.to_string())?;
        let map =
            mods::info_file_fields(&musutils::fs::expand(&p), &list).map_err(|e| e.to_string())?;
        json_out(&map)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_info_as(
    path: *const c_char,
    fields: *const c_char,
    format: *const c_char,
) -> *mut c_char {
    catch_cstr(|| {
        let p = unsafe { cstr_to_string(path) }?;
        let fmt_raw = unsafe { cstr_to_string(format) }?;
        let fmt = mods::Format::parse(&fmt_raw).map_err(|e| e.to_string())?;
        let fields_parsed = match unsafe { opt_cstr_to_string(fields) }? {
            Some(s) if !s.is_empty() => Some(mods::parse_fields(&s).map_err(|e| e.to_string())?),
            _ => None,
        };
        let out = mods::info_file_as(&musutils::fs::expand(&p), fields_parsed.as_deref(), fmt)
            .map_err(|e| e.to_string())?;
        Ok(string_to_c(out))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_scan_as(
    dir: *const c_char,
    fields: *const c_char,
    format: *const c_char,
) -> *mut c_char {
    catch_cstr(|| {
        let d = unsafe { cstr_to_string(dir) }?;
        let fmt_raw = unsafe { cstr_to_string(format) }?;
        let fmt = mods::Format::parse(&fmt_raw).map_err(|e| e.to_string())?;
        let fields_parsed = match unsafe { opt_cstr_to_string(fields) }? {
            Some(s) if !s.is_empty() => Some(mods::parse_fields(&s).map_err(|e| e.to_string())?),
            _ => None,
        };
        let out = mods::scan_as(&musutils::fs::expand(&d), fields_parsed.as_deref(), fmt)
            .map_err(|e| e.to_string())?;
        Ok(string_to_c(out))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_enable(path: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let p = unsafe { cstr_to_string(path) }?;
        let new = mods::enable(&musutils::fs::expand(&p)).map_err(|e| e.to_string())?;
        Ok(string_to_c(new.to_string_lossy().into_owned()))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_disable(path: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let p = unsafe { cstr_to_string(path) }?;
        let new = mods::disable(&musutils::fs::expand(&p)).map_err(|e| e.to_string())?;
        Ok(string_to_c(new.to_string_lossy().into_owned()))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_toggle(path: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let p = unsafe { cstr_to_string(path) }?;
        let (new, enabled) = mods::toggle(&musutils::fs::expand(&p)).map_err(|e| e.to_string())?;
        json_out(&serde_json::json!({
            "path": new.to_string_lossy(),
            "enabled": enabled,
        }))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_resman_mods_is_enabled(path: *const c_char) -> i32 {
    catch_i32(|| {
        let p = unsafe { cstr_to_string(path) }?;
        if mods::is_enabled(&musutils::fs::expand(&p)) {
            Ok(())
        } else {
            Err("disabled".to_string())
        }
    })
}
