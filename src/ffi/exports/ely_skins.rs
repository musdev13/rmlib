#![allow(clippy::missing_safety_doc)]

use serde::de::DeserializeOwned;
use serde_json::json;

use super::helpers::*;
use crate::extra::ely::skins::browser::{Browser, import_session};
use crate::extra::ely::skins::{
    ElySession, ElySkins, SkinEdit, SkinFilter, SkinFormat, delete_session_at, resolve_session,
    save_png, save_session_at,
};

/// Read an optional field, rejecting values of the wrong type.
fn field<T: DeserializeOwned>(v: &Value, key: &str) -> Result<Option<T>, String> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => serde_json::from_value(value.clone())
            .map(Some)
            .map_err(|e| format!("invalid {key}: {e}")),
    }
}

fn required<T: DeserializeOwned>(v: &Value, key: &str) -> Result<T, String> {
    field(v, key)?.ok_or_else(|| format!("missing {key}"))
}

fn from_opts<T: DeserializeOwned>(v: &Value) -> Result<T, String> {
    serde_json::from_value(v.clone()).map_err(|e| format!("invalid options: {e}"))
}

fn auth_path(v: &Value) -> Option<PathBuf> {
    get_opt_pathbuf(v, "auth_path").map(musutils::fs::expand)
}

fn account(v: &Value) -> Result<ElySkins, String> {
    let cookie: Option<String> = field(v, "cookie")?;
    resolve_session(cookie.as_deref(), auth_path(v).as_deref())
        .map(ElySkins::new)
        .map_err(|e| e.to_string())
}

/// Run an operation that takes JSON options and returns JSON.
fn call<T, F>(opts_json: *const c_char, f: F) -> *mut c_char
where
    T: serde::Serialize,
    F: FnOnce(Value) -> Result<T, String>,
{
    catch_cstr(|| json_out(&f(parse_json_arg(opts_json)?)?))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_session_import(opts_json: *const c_char) -> *mut c_char {
    call(opts_json, |v| {
        let browser: Browser = field(&v, "browser")?.unwrap_or_default();
        let profile = get_opt_pathbuf(&v, "profile").map(musutils::fs::expand);
        block_on(async {
            let imported = import_session(browser, profile.as_deref()).await?;
            let account = ElySkins::new(imported.session.clone()).whoami().await?;
            save_session_at(auth_path(&v).as_deref(), &imported.session)?;
            Ok(json!({
                "browser": imported.browser,
                "profile": imported.profile,
                "account": account,
            }))
        })
        .map_err(|e: crate::extra::ely::skins::ElySkinsError| e.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_session_set(opts_json: *const c_char) -> *mut c_char {
    call(opts_json, |v| {
        let cookie: String = required(&v, "cookie")?;
        let session = ElySession::parse(&cookie).map_err(|e| e.to_string())?;
        let account =
            block_on(ElySkins::new(session.clone()).whoami()).map_err(|e| e.to_string())?;
        save_session_at(auth_path(&v).as_deref(), &session).map_err(|e| e.to_string())?;
        Ok(account)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_session_logout(opts_json: *const c_char) -> i32 {
    catch_i32(|| {
        let v = parse_json_arg(opts_json)?;
        delete_session_at(auth_path(&v).as_deref()).map_err(|e| e.to_string())?;
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_whoami(opts_json: *const c_char) -> *mut c_char {
    call(opts_json, |v| {
        block_on(account(&v)?.whoami()).map_err(|e| e.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_skins_list(opts_json: *const c_char) -> *mut c_char {
    call(opts_json, |v| {
        let filter: SkinFilter = from_opts(&v)?;
        block_on(ElySkins::anonymous().list(&filter)).map_err(|e| e.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_skins_mine(opts_json: *const c_char) -> *mut c_char {
    call(opts_json, |v| {
        let filter: SkinFilter = from_opts(&v)?;
        block_on(account(&v)?.mine(&filter)).map_err(|e| e.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_skins_stored(opts_json: *const c_char) -> *mut c_char {
    call(opts_json, |v| {
        let filter: SkinFilter = from_opts(&v)?;
        block_on(account(&v)?.stored(&filter)).map_err(|e| e.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_skins_tags(term: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let term = unsafe { cstr_to_string(term) }?;
        json_out(&block_on(ElySkins::anonymous().tags(&term)).map_err(|e| e.to_string())?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_skins_users(term: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let term = unsafe { cstr_to_string(term) }?;
        json_out(&block_on(ElySkins::anonymous().users(&term)).map_err(|e| e.to_string())?)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn rmlib_ely_skins_info(id: u64) -> *mut c_char {
    catch_cstr(|| json_out(&block_on(ElySkins::anonymous().info(id)).map_err(|e| e.to_string())?))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_skins_download(opts_json: *const c_char) -> *mut c_char {
    call(opts_json, |v| {
        let id: u64 = required(&v, "id")?;
        let path = musutils::fs::expand(required::<PathBuf>(&v, "path")?);
        let format: SkinFormat = field(&v, "format")?.unwrap_or_default();
        let bytes =
            block_on(ElySkins::anonymous().download(id, format)).map_err(|e| e.to_string())?;
        save_png(&path, &bytes, get_bool_field(&v, "overwrite", false))
            .map_err(|e| e.to_string())?;
        Ok(json!({"path": path, "bytes": bytes.len()}))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_skins_upload(opts_json: *const c_char) -> *mut c_char {
    call(opts_json, |v| {
        let path = musutils::fs::expand(required::<PathBuf>(&v, "path")?);
        let png = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        block_on(account(&v)?.upload(png)).map_err(|e| e.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_skins_edit(opts_json: *const c_char) -> *mut c_char {
    call(opts_json, |v| {
        let id: u64 = required(&v, "id")?;
        let edit: SkinEdit = from_opts(&v)?;
        block_on(account(&v)?.edit(id, &edit)).map_err(|e| e.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_skins_delete(opts_json: *const c_char) -> *mut c_char {
    call(opts_json, |v| {
        let id: u64 = required(&v, "id")?;
        block_on(account(&v)?.delete(id)).map_err(|e| e.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_skins_apply(opts_json: *const c_char) -> *mut c_char {
    call(opts_json, |v| {
        let id: u64 = required(&v, "id")?;
        block_on(account(&v)?.apply(id)).map_err(|e| e.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_ely_skins_takeoff(opts_json: *const c_char) -> *mut c_char {
    call(opts_json, |v| {
        block_on(account(&v)?.takeoff()).map_err(|e| e.to_string())
    })
}
