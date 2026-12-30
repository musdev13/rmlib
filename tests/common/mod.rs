#![allow(dead_code)]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

pub struct TempDir {
    path: PathBuf,
}

// The key of the logins must not land in the password store of whoever runs the tests
#[cfg(target_os = "linux")]
fn hide_password_store() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent");
    });
}

impl TempDir {
    pub fn new(prefix: &str) -> Self {
        #[cfg(target_os = "linux")]
        hide_password_store();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let name = format!("rmlib_{}_{}_{}_{}", prefix, std::process::id(), id, nanos);
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).expect("failed to create temp dir");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn join(&self, p: &str) -> PathBuf {
        self.path.join(p)
    }

    pub fn write(&self, rel: &str, content: &[u8]) -> PathBuf {
        let full = self.path.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("failed to create parent");
        }
        fs::write(&full, content).expect("failed to write file");
        full
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub fn env_lock() -> MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|p| p.into_inner())
}

pub struct HomeGuard {
    _guard: MutexGuard<'static, ()>,
    saved_home: Option<OsString>,
    #[cfg(target_os = "linux")]
    saved_xdg_config_home: Option<OsString>,
    #[cfg(windows)]
    saved_userprofile: Option<OsString>,
    #[cfg(windows)]
    saved_appdata: Option<OsString>,
}

impl HomeGuard {
    pub fn new(home: &Path) -> Self {
        let guard = env_lock();
        let saved_home = std::env::var_os("HOME");
        unsafe {
            std::env::set_var("HOME", home);
        }
        #[cfg(target_os = "linux")]
        let saved_xdg_config_home = {
            let saved = std::env::var_os("XDG_CONFIG_HOME");
            unsafe {
                std::env::set_var("XDG_CONFIG_HOME", home.join(".config"));
            }
            saved
        };
        #[cfg(windows)]
        let saved_userprofile = {
            let saved = std::env::var_os("USERPROFILE");
            unsafe {
                std::env::set_var("USERPROFILE", home);
            }
            saved
        };
        #[cfg(windows)]
        let saved_appdata = {
            let saved = std::env::var_os("APPDATA");
            unsafe {
                std::env::set_var("APPDATA", home.join("AppData").join("Roaming"));
            }
            saved
        };
        Self {
            _guard: guard,
            saved_home,
            #[cfg(target_os = "linux")]
            saved_xdg_config_home,
            #[cfg(windows)]
            saved_userprofile,
            #[cfg(windows)]
            saved_appdata,
        }
    }
}

impl Drop for HomeGuard {
    fn drop(&mut self) {
        unsafe {
            match &self.saved_home {
                Some(v) => std::env::set_var("HOME", v),
                None => std::env::remove_var("HOME"),
            }
        }
        #[cfg(target_os = "linux")]
        unsafe {
            match &self.saved_xdg_config_home {
                Some(v) => std::env::set_var("XDG_CONFIG_HOME", v),
                None => std::env::remove_var("XDG_CONFIG_HOME"),
            }
        }
        #[cfg(windows)]
        unsafe {
            match &self.saved_userprofile {
                Some(v) => std::env::set_var("USERPROFILE", v),
                None => std::env::remove_var("USERPROFILE"),
            }
        }
        #[cfg(windows)]
        unsafe {
            match &self.saved_appdata {
                Some(v) => std::env::set_var("APPDATA", v),
                None => std::env::remove_var("APPDATA"),
            }
        }
    }
}

// Java 99 does not exist, so a fake JDK of that version is the only match on any machine
pub fn fake_jdk(home: &Path, os_arch: &str) -> PathBuf {
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    let java = home.join("bin").join(exe);
    write_file(&java, b"");
    let release = format!("JAVA_VERSION=\"99.0.1\"\nOS_ARCH=\"{os_arch}\"\n");
    write_file(&home.join("release"), release.as_bytes());
    java
}

// HOME is moved too, so ~/.jdks and .minecraft of the real user are not searched
pub struct JavaHomeGuard {
    _home: HomeGuard,
    saved: Option<OsString>,
}

impl JavaHomeGuard {
    pub fn new(java_home: &Path, home: &Path) -> Self {
        let guard = HomeGuard::new(home);
        let saved = std::env::var_os("JAVA_HOME");
        unsafe {
            std::env::set_var("JAVA_HOME", java_home);
        }
        Self {
            _home: guard,
            saved,
        }
    }
}

impl Drop for JavaHomeGuard {
    fn drop(&mut self) {
        unsafe {
            match &self.saved {
                Some(v) => std::env::set_var("JAVA_HOME", v),
                None => std::env::remove_var("JAVA_HOME"),
            }
        }
    }
}

pub fn write_file(path: &Path, content: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("failed to create parent");
    }
    fs::write(path, content).expect("failed to write file");
}
