//! Whether a running game holds the world.
//!
//! Java locks `session.lock` with a POSIX record lock on Unix and `LockFileEx` on
//! Windows. Versions that do not lock the file cannot be detected.

use std::path::Path;

pub(super) fn in_use(world: &Path) -> bool {
    locked(&world.join("session.lock"))
}

#[cfg(unix)]
fn locked(path: &Path) -> bool {
    use std::os::fd::AsRawFd;
    // Never a pipe: opening one would block
    if !path.is_file() {
        return false;
    }
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    // SAFETY: `flock` is plain data and zero is a valid value for every field
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = libc::F_WRLCK as _;
    lock.l_whence = libc::SEEK_SET as _;
    // SAFETY: the descriptor is open and `lock` outlives the call, which only fills it
    let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut lock) };
    result == 0 && lock.l_type != libc::F_UNLCK as libc::c_short
}

#[cfg(windows)]
fn locked(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let file = match std::fs::File::options().read(true).write(true).open(path) {
        Ok(file) => file,
        // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION
        Err(e) => return matches!(e.raw_os_error(), Some(32 | 33)),
    };
    matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
}

#[cfg(not(any(unix, windows)))]
fn locked(_path: &Path) -> bool {
    false
}
