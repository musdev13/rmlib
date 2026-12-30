use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows_sys::core::BOOL;

pub(crate) fn protect(data: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: `input` points to `data`, which outlives the call and is not written to.
    convert(data, |input, output| unsafe {
        CryptProtectData(
            input,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            output,
        )
    })
}

/// Decrypt data protected for the current Windows user.
pub(crate) fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: `input` points to `data`, which outlives the call and is not written to.
    convert(data, |input, output| unsafe {
        CryptUnprotectData(
            input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            output,
        )
    })
}

fn convert(
    data: &[u8],
    function: impl FnOnce(*const CRYPT_INTEGER_BLOB, *mut CRYPT_INTEGER_BLOB) -> BOOL,
) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).ok()?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    if function(&input, &mut output) == 0 || output.pbData.is_null() {
        return None;
    }
    // SAFETY: On success `output` is a LocalAlloc buffer of `cbData` bytes, copied and then freed.
    unsafe {
        let converted = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Some(converted)
    }
}
