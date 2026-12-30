//! What the player looks at. Only Windows tells every program.

use std::time::Duration;

/// How long mouse and keyboard were not touched. A gamepad does not count.
#[cfg(windows)]
pub fn idle() -> Option<Duration> {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `last` outlives the call and has its size set
    let now = unsafe {
        if GetLastInputInfo(&mut last) == 0 {
            return None;
        }
        GetTickCount()
    };
    // The count begins again after 49 days
    let idle = Duration::from_millis(now.wrapping_sub(last.dwTime).into());
    Some(idle)
}

#[cfg(not(windows))]
pub fn idle() -> Option<Duration> {
    None
}

/// Tells whether the window in front belongs to a program started by this one.
#[derive(Debug, Default)]
pub struct Foreground {
    /// The process last found in front, and whether it is one of ours.
    #[cfg(windows)]
    known: Option<(u32, bool)>,
}

impl Foreground {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(windows)]
    pub fn is_ours(&mut self) -> Option<bool> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };

        let mut owner = 0;
        // SAFETY: `owner` outlives the call, and a window that is gone is only an error
        unsafe {
            let window = GetForegroundWindow();
            if window.is_null() || GetWindowThreadProcessId(window, &mut owner) == 0 {
                return None;
            }
        }
        if let Some((_, ours)) = self.known.filter(|(process, _)| *process == owner) {
            return Some(ours);
        }
        let ours = started_by(owner, std::process::id())?;
        self.known = Some((owner, ours));
        Some(ours)
    }

    #[cfg(not(windows))]
    pub fn is_ours(&mut self) -> Option<bool> {
        None
    }
}

/// Directly or through others.
#[cfg(windows)]
pub(super) fn started_by(process: u32, starter: u32) -> Option<bool> {
    use std::collections::HashMap;

    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    let mut parents = HashMap::new();
    // SAFETY: `entry` has its size set and outlives the calls; the handle is closed once
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if list == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(list, &mut entry);
        while more != 0 {
            parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
            more = Process32NextW(list, &mut entry);
        }
        CloseHandle(list);
    }
    let mut at = process;
    // Numbers are given again, so the way up may go round
    for _ in 0..parents.len() {
        at = *parents.get(&at)?;
        if at == starter {
            return Some(true);
        }
        if !parents.contains_key(&at) {
            break;
        }
    }
    Some(false)
}
