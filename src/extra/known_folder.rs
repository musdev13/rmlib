//! Folders that a user of Windows may have moved.

use std::path::PathBuf;

/// The folder with one of the `FOLDERID` identifiers.
pub(super) fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;

    let mut path = std::ptr::null_mut();
    // SAFETY: on success `path` is a string that ends with a zero; it is freed in any case
    unsafe {
        let done = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut path);
        let found = (done >= 0 && !path.is_null()).then(|| {
            let length = (0..).take_while(|at| *path.add(*at) != 0).count();
            std::ffi::OsString::from_wide(std::slice::from_raw_parts(path, length)).into()
        });
        CoTaskMemFree(path.cast());
        found
    }
}
