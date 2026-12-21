use super::helpers::*;
use crate::core::cancellation::CancellationToken;

/// Opaque cancellation handle for long-running rmlib calls.
pub type RmlibCancellation = CancellationToken;

#[unsafe(no_mangle)]
pub extern "C" fn rmlib_cancellation_new() -> *mut RmlibCancellation {
    Box::into_raw(Box::new(CancellationToken::new()))
}

/// # Safety
/// `token` must be null or point to a live handle returned by `rmlib_cancellation_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_cancellation_cancel(token: *const RmlibCancellation) -> i32 {
    catch_i32(|| {
        let token =
            unsafe { token.as_ref() }.ok_or_else(|| "cancellation token is null".to_string())?;
        token.cancel();
        Ok(())
    })
}

/// # Safety
/// `token` must be null or a live handle returned by `rmlib_cancellation_new`, freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmlib_cancellation_free(token: *mut RmlibCancellation) {
    if !token.is_null() {
        drop(unsafe { Box::from_raw(token) });
    }
}
