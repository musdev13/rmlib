#![allow(clippy::missing_safety_doc)]

use super::helpers::*;
#[cfg(feature = "core")]
use crate::core::run::LaunchOptions;

#[cfg(feature = "core")]
pub(super) fn parse_run_options(v: &Value) -> Result<(LaunchOptions, bool), String> {
    let logs = get_bool_field(v, "logs", false);
    let game_path = get_str_field(v, "game_path").unwrap_or_default();
    if game_path.is_empty() && !logs {
        eprintln!(
            "{}: game_path is empty, using the current directory",
            musutils::types::Status::Warn.as_colored_str()
        );
    }
    let version_id = get_str_field(v, "version_id");
    let version_json = get_str_field(v, "version_json");
    let client_jar = get_str_field(v, "client_jar");
    let (version_id, version_json, client_jar) = if version_json.is_some() || client_jar.is_some() {
        let files = crate::core::run::launch_files(
            version_id.as_deref(),
            version_json.as_deref(),
            client_jar.as_deref(),
        )?;
        (files.version_id, files.version_json, files.client_jar)
    } else {
        (version_id.ok_or("missing version_id")?, None, None)
    };
    let opts = LaunchOptions {
        version_id,
        version_json,
        client_jar,
        fabric_version: get_str_field(v, "fabric_version"),
        quilt_version: get_str_field(v, "quilt_version"),
        neoforge_version: get_str_field(v, "neoforge_version"),
        forge_version: get_str_field(v, "forge_version"),
        ram_count: get_str_field(v, "ram_count").unwrap_or_else(|| "2G".to_string()),
        username: get_str_field(v, "username").ok_or("missing username")?,
        profile_name: get_str_field(v, "profile_name"),
        uuid: get_str_field(v, "uuid").unwrap_or_default(),
        xuid: get_str_field(v, "xuid").unwrap_or_default(),
        token: get_str_field(v, "token").unwrap_or_default(),
        ely: get_bool_field(v, "ely", false),
        betafix: get_bool_field(v, "betafix", false),
        versions_path: get_str_field(v, "versions_path").ok_or("missing versions_path")?,
        assets_path: get_str_field(v, "assets_path").ok_or("missing assets_path")?,
        libs_path: get_str_field(v, "libs_path").ok_or("missing libs_path")?,
        native_path: get_str_field(v, "native_path").unwrap_or_default(),
        game_path,
        spawn_path: get_str_field(v, "spawn_path").filter(|s| !s.is_empty()),
        java_path: get_str_field(v, "java_path"),
        runtime_path: get_str_field(v, "runtime_path"),
        custom_jvm_args: get_string_list_field(v, "custom_jvm_args"),
        custom_game_args: get_string_list_field(v, "custom_game_args"),
    };
    Ok((opts, logs))
}

#[cfg(feature = "core")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_run_client(opts_json: *const c_char) -> i32 {
    catch_i32(|| {
        let v = parse_json_arg(opts_json)?;
        let (opts, _) = parse_run_options(&v)?;
        block_on(crate::core::run::run_client(&opts))?;
        Ok(())
    })
}

#[cfg(feature = "core")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_run_client_to_log(
    opts_json: *const c_char,
    log_path: *const c_char,
) -> i32 {
    catch_i32(|| {
        let v = parse_json_arg(opts_json)?;
        let (opts, _) = parse_run_options(&v)?;
        let log_path = unsafe { cstr_to_string(log_path) }?;
        block_on(crate::core::run::run_client_to_log(
            &opts,
            &musutils::fs::expand(&log_path),
        ))?;
        Ok(())
    })
}

#[cfg(feature = "core")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_build_argv(opts_json: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let v = parse_json_arg(opts_json)?;
        let (opts, logs) = parse_run_options(&v)?;
        block_on(crate::core::run::prepare_log_config(&opts))?;
        let argv = crate::core::run::build_argv(&opts, logs)?;
        json_out(&argv)
    })
}

#[cfg(feature = "core")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_build_command(opts_json: *const c_char) -> *mut c_char {
    catch_cstr(|| {
        let v = parse_json_arg(opts_json)?;
        let (opts, logs) = parse_run_options(&v)?;
        block_on(crate::core::run::prepare_log_config(&opts))?;
        let s = crate::core::run::build_command(&opts, logs)?;
        Ok(string_to_c(s))
    })
}
#[test]
fn omitted_spawn_dir() {
    let json = serde_json::json!({"version_id":"1","username":"Test","versions_path":"v","libs_path":"l","assets_path":"a","game_path":"game"});
    assert!(parse_run_options(&json).unwrap().0.spawn_path.is_none());
}

#[test]
fn files_name_the_version_and_become_absolute() {
    let mut json = serde_json::json!({"username":"Test","versions_path":"v","libs_path":"l","assets_path":"a","client_jar":"Cargo.toml","version_id":"1"});
    let opts = parse_run_options(&json).unwrap().0;
    assert!(std::path::Path::new(&opts.client_jar.unwrap()).is_absolute());
    assert_eq!(opts.version_json, None);
    json["version_json"] = "none.json".into();
    assert!(parse_run_options(&json).unwrap_err().contains("none.json"));
}
