#![allow(clippy::missing_safety_doc)]

use super::helpers::*;
use super::run::parse_run_options;
use crate::core::run::{GameHandle, spawn_client};

/// Opaque handle to a running game, freed with `rmlib_game_free`
pub type RmlibGame = GameHandle;

unsafe fn game_ref<'a>(game: *const RmlibGame) -> Result<&'a RmlibGame, String> {
    unsafe { game.as_ref() }.ok_or_else(|| "game handle is null".to_string())
}

fn write_exit_code(status: std::process::ExitStatus, exit_code: *mut i32) {
    if !exit_code.is_null() {
        // No code means the process was ended by a signal
        unsafe { *exit_code = status.code().unwrap_or(-1) };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_spawn_client(opts_json: *const c_char) -> *mut RmlibGame {
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let v = parse_json_arg(opts_json)?;
        let (opts, _) = parse_run_options(&v)?;
        let capture = get_bool_field(&v, "capture_output", false);
        block_on(spawn_client(&opts, capture))
    }));
    match result {
        Ok(Ok(game)) => Box::into_raw(Box::new(game)),
        Ok(Err(e)) => {
            set_last_error(e);
            std::ptr::null_mut()
        }
        Err(p) => {
            set_last_error(panic_msg(&*p));
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_game_pid(game: *const RmlibGame) -> i64 {
    match unsafe { game.as_ref() }.and_then(|g| g.pid()) {
        Some(pid) => i64::from(pid),
        None => -1,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_game_next_line(game: *const RmlibGame) -> *mut c_char {
    catch_cstr(|| {
        let game = unsafe { game_ref(game) }?;
        match block_on(game.next_line()) {
            Some(line) => json_out(&line),
            None => Ok(std::ptr::null_mut()),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_game_kill(game: *const RmlibGame) -> i32 {
    catch_i32(|| {
        unsafe { game_ref(game) }?.kill();
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_game_wait(game: *const RmlibGame, exit_code: *mut i32) -> i32 {
    catch_i32(|| {
        let status = block_on(unsafe { game_ref(game) }?.wait())?;
        write_exit_code(status, exit_code);
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_game_try_wait(game: *const RmlibGame, exit_code: *mut i32) -> i32 {
    let mut exited = false;
    let result = catch_i32(|| {
        if let Some(status) = unsafe { game_ref(game) }?.try_wait() {
            write_exit_code(status?, exit_code);
            exited = true;
        }
        Ok(())
    });
    if exited { 1 } else { result }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_game_free(game: *mut RmlibGame) {
    if !game.is_null() {
        drop(unsafe { Box::from_raw(game) });
    }
}
