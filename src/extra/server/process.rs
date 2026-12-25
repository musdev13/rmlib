//! Telling a process from another one that got its number later.

use serde::{Deserialize, Serialize};

/// A process by its number and the time it was started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ProcessId {
    pub pid: u32,
    /// In the form of this system; `None` where it does not tell.
    pub started: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Life {
    Gone,
    Alive,
    /// A process has the number, and nothing tells whether it is this one.
    Unknown,
}

enum Started {
    NoProcess,
    At(String),
    #[allow(dead_code)]
    Unknown,
}

impl ProcessId {
    pub fn of(pid: u32) -> Self {
        let started = match started(pid) {
            Started::At(time) => Some(time),
            _ => None,
        };
        Self { pid, started }
    }

    pub fn life(&self) -> Life {
        self.compare(started(self.pid))
    }

    fn compare(&self, now: Started) -> Life {
        match (now, &self.started) {
            (Started::NoProcess, _) => Life::Gone,
            (Started::At(now), Some(then)) if now == *then => Life::Alive,
            (Started::At(_), Some(_)) => Life::Gone,
            _ => Life::Unknown,
        }
    }

    /// Ends exactly this process: asked to where the system can (`SIGTERM`), or at
    /// once with `force`. One that is gone or not known for sure is left alone.
    #[cfg(unix)]
    pub fn end(&self, force: bool) -> std::io::Result<()> {
        if self.life() != Life::Alive {
            return Ok(());
        }
        let pid = libc::pid_t::try_from(self.pid).map_err(std::io::Error::other)?;
        let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
        // SAFETY: no memory is involved; a positive number is one process, never a group
        if pid > 1 && unsafe { libc::kill(pid, signal) } != 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                return Err(error);
            }
        }
        Ok(())
    }

    /// The only way on Windows is by force.
    #[cfg(windows)]
    pub fn end(&self, _force: bool) -> std::io::Result<()> {
        use windows_sys::Win32::System::Threading::{PROCESS_TERMINATE, TerminateProcess};
        // The process that is checked is the one that is ended: the handle keeps its number
        let Some(process) = windows::Process::open(self.pid, PROCESS_TERMINATE) else {
            return match self.life() {
                Life::Alive => Err(std::io::Error::last_os_error()),
                _ => Ok(()),
            };
        };
        if self.compare(process.started()) != Life::Alive {
            return Ok(());
        }
        // SAFETY: the handle is open
        if unsafe { TerminateProcess(process.handle(), 1) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    #[cfg(not(any(unix, windows)))]
    pub fn end(&self, _force: bool) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

#[cfg(target_os = "linux")]
fn started(pid: u32) -> Started {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return if std::path::Path::new("/proc/self/stat").exists() {
            Started::NoProcess
        } else {
            Started::Unknown
        };
    };
    // `pid (name) state ppid ...`, and the name may hold spaces and brackets
    let fields: Vec<&str> = stat
        .rfind(')')
        .map(|end| stat[end + 1..].split_whitespace().collect())
        .unwrap_or_default();
    match (fields.first(), fields.get(19)) {
        // Ended, and only not yet waited for
        (Some(&("Z" | "X")), _) => Started::NoProcess,
        // Counted from the start of the system
        (Some(_), Some(ticks)) => {
            let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id");
            Started::At(format!("{} {ticks}", boot.unwrap_or_default().trim()))
        }
        _ => Started::Unknown,
    }
}

#[cfg(target_os = "macos")]
fn started(pid: u32) -> Started {
    let Ok(id) = libc::c_int::try_from(pid) else {
        return Started::NoProcess;
    };
    // SAFETY: `proc_bsdinfo` is plain data and zero is a valid value for every field
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: the buffer has the given size and outlives the call
    let filled =
        unsafe { libc::proc_pidinfo(id, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    if filled == size {
        Started::At(format!(
            "{}.{:06}",
            info.pbi_start_tvsec, info.pbi_start_tvusec
        ))
    } else {
        without_time(id)
    }
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn started(pid: u32) -> Started {
    libc::pid_t::try_from(pid).map_or(Started::NoProcess, without_time)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn without_time(pid: libc::pid_t) -> Started {
    // SAFETY: signal 0 only asks whether the process exists
    let there = unsafe { libc::kill(pid, 0) } == 0
        || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH);
    if there {
        Started::Unknown
    } else {
        Started::NoProcess
    }
}

#[cfg(windows)]
fn started(pid: u32) -> Started {
    use windows_sys::Win32::Foundation::ERROR_INVALID_PARAMETER;
    match windows::Process::open(pid, 0) {
        Some(process) => process.started(),
        None => match std::io::Error::last_os_error().raw_os_error() {
            Some(code) if code as u32 == ERROR_INVALID_PARAMETER => Started::NoProcess,
            _ => Started::Unknown,
        },
    }
}

#[cfg(not(any(unix, windows)))]
fn started(_pid: u32) -> Started {
    Started::Unknown
}

#[cfg(windows)]
mod windows {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        WaitForSingleObject,
    };

    use super::Started;

    pub struct Process(HANDLE);

    impl Process {
        pub fn open(pid: u32, access: u32) -> Option<Self> {
            let access = access | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
            // SAFETY: no memory is involved; the handle is closed on drop
            let handle = unsafe { OpenProcess(access, 0, pid) };
            // Not `then_some`: dropping what it does not return would close the null
            // handle, and that replaces the error the caller looks at
            (!handle.is_null()).then(|| Self(handle))
        }

        pub fn handle(&self) -> HANDLE {
            self.0
        }

        pub fn started(&self) -> Started {
            // SAFETY: the handle is open
            if unsafe { WaitForSingleObject(self.0, 0) } == WAIT_OBJECT_0 {
                return Started::NoProcess;
            }
            let mut times = [FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            }; 4];
            let [created, exited, kernel, user] = &mut times;
            // SAFETY: the handle is open and the times outlive the call
            if unsafe { GetProcessTimes(self.0, created, exited, kernel, user) } == 0 {
                return Started::Unknown;
            }
            Started::At(format!(
                "{}",
                u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime)
            ))
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            // SAFETY: opened by `open` and closed once
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reused_number_is_another_process() {
        let me = ProcessId::of(std::process::id());
        if cfg!(any(target_os = "linux", target_os = "macos", windows)) {
            assert_eq!(me.life(), Life::Alive);
        }
        let mut other = me.clone();
        other.started = Some("1".into());
        if me.started.is_some() {
            assert_eq!(other.life(), Life::Gone);
        }
        other.started = None;
        assert_eq!(other.life(), Life::Unknown);
        // Neither ends this test
        other.end(true).unwrap();
        other.started = Some("1".into());
        other.end(true).unwrap();

        let test = std::env::current_exe().unwrap();
        let mut child = std::process::Command::new(test)
            .arg("--list")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let ended = ProcessId::of(child.id());
        child.wait().unwrap();
        drop(child);
        assert_eq!(ended.life(), Life::Gone);
    }
}
