//! Free disk space, checked before something large is written.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

struct Disk {
    id: String,
    name: String,
    free: u64,
}

/// Bytes to write, by directory.
#[derive(Default)]
pub(crate) struct Needed(HashMap<PathBuf, u64>);

impl Needed {
    pub fn add(&mut self, dir: &Path, bytes: u64) {
        let known = self.0.entry(dir.to_path_buf()).or_default();
        *known = known.saturating_add(bytes);
    }

    /// A file that replaces the one at `path`.
    pub fn replace(&mut self, path: &Path, bytes: u64) {
        let old = path.metadata().map_or(0, |old| old.len());
        self.add(path.parent().unwrap_or(path), bytes.saturating_sub(old));
    }

    /// A disk that does not tell is taken for large enough.
    pub fn check(&self) -> io::Result<()> {
        self.check_with(disk_of)
    }

    fn check_with(&self, disk_of: impl Fn(&Path) -> Option<Disk>) -> io::Result<()> {
        let mut disks: HashMap<String, (Disk, u64)> = HashMap::new();
        for (dir, bytes) in &self.0 {
            let Some(disk) = existing(dir).and_then(|dir| disk_of(&dir)) else {
                continue;
            };
            let (_, needed) = disks.entry(disk.id.clone()).or_insert((disk, 0));
            *needed = needed.saturating_add(*bytes);
        }
        match disks
            .into_values()
            .find(|(disk, needed)| disk.free < *needed)
        {
            None => Ok(()),
            Some((disk, needed)) => Err(io::Error::new(
                io::ErrorKind::StorageFull,
                format!(
                    "not enough space on {}: {} needed, {} free",
                    disk.name,
                    size(needed),
                    size(disk.free)
                ),
            )),
        }
    }
}

pub(crate) fn check_space(dir: &Path, bytes: u64) -> io::Result<()> {
    let mut needed = Needed::default();
    needed.add(dir, bytes);
    needed.check()
}

#[cfg(feature = "instances")]
pub(crate) fn check_copy(from: &Path, to: &Path, bytes: u64) -> io::Result<()> {
    // APFS, Btrfs and XFS copy a file on the same disk without taking space
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let device = |path: &Path| existing(path)?.metadata().ok().map(|m| m.dev());
        if device(from).is_some_and(|from| device(to) == Some(from)) {
            return Ok(());
        }
    }
    #[cfg(not(unix))]
    let _ = from;
    check_space(to, bytes)
}

/// `dir` or the nearest directory above it that exists.
fn existing(dir: &Path) -> Option<PathBuf> {
    let dir = std::path::absolute(dir).ok()?;
    dir.ancestors().find(|d| d.is_dir()).map(Path::to_path_buf)
}

fn size(bytes: u64) -> String {
    let mib = bytes as f64 / (1024.0 * 1024.0);
    if mib < 1024.0 {
        format!("{mib:.1} MiB")
    } else {
        format!("{:.1} GiB", mib / 1024.0)
    }
}

#[cfg(windows)]
fn disk_of(dir: &Path) -> Option<Disk> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetVolumePathNameW};

    let path: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    // The volume is a beginning of the path, with a separator at the end
    let mut volume = vec![0u16; path.len() + 1];
    let mut free = 0;
    // SAFETY: both strings end with a zero, and the length is that of the buffer
    unsafe {
        if GetVolumePathNameW(path.as_ptr(), volume.as_mut_ptr(), volume.len() as u32) == 0
            || GetDiskFreeSpaceExW(
                path.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) == 0
        {
            return None;
        }
    }
    let end = volume.iter().position(|unit| *unit == 0)?;
    let name = String::from_utf16_lossy(&volume[..end]);
    Some(Disk {
        id: name.to_lowercase(),
        name,
        free,
    })
}

#[cfg(unix)]
fn disk_of(dir: &Path) -> Option<Disk> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;

    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: the path ends with a zero, and the structure is only written to
    let stat = unsafe {
        let mut stat: libc::statvfs = std::mem::zeroed();
        // Some network and FUSE file systems answer with zeros
        if libc::statvfs(path.as_ptr(), &mut stat) != 0 || stat.f_blocks == 0 {
            return None;
        }
        stat
    };
    // The types differ between systems
    #[allow(clippy::unnecessary_cast)]
    let free = (stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64);
    Some(Disk {
        id: dir.metadata().ok()?.dev().to_string(),
        name: dir.display().to_string(),
        free,
    })
}

#[cfg(not(any(unix, windows)))]
fn disk_of(_dir: &Path) -> Option<Disk> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directories_of_one_disk_are_added_up() {
        let root = tempfile::tempdir().unwrap();
        for name in ["a", "b", "c", "silent"] {
            std::fs::create_dir(root.path().join(name)).unwrap();
        }
        // `a` and `b` are on one disk, `c` on another
        let disk_of = |dir: &Path| {
            let name = dir.file_name()?.to_str()?;
            let id = match name {
                "a" | "b" => "first",
                "c" => "second",
                _ => return None,
            };
            Some(Disk {
                id: id.into(),
                name: id.into(),
                free: 100 << 20,
            })
        };
        let check = |wanted: &[(&str, u64)]| {
            let mut needed = Needed::default();
            for (dir, mib) in wanted {
                needed.add(&root.path().join(dir), mib << 20);
            }
            needed
                .check_with(disk_of)
                .map_err(|e| (e.kind(), e.to_string()))
        };
        assert_eq!(check(&[("a", 60), ("c", 100), ("silent", 9999)]), Ok(()));
        assert_eq!(check(&[("a/x/y", 100)]), Ok(()));
        let message = "not enough space on first: 120.0 MiB needed, 100.0 MiB free";
        let full = Err((io::ErrorKind::StorageFull, message.to_string()));
        assert_eq!(check(&[("a", 60), ("b/x", 50), ("b", 10), ("c", 1)]), full);

        let old = root.path().join("a/old");
        std::fs::write(&old, [0; 1000]).unwrap();
        let mut needed = Needed::default();
        needed.replace(&old, (100 << 20) + 1000);
        assert!(needed.check_with(disk_of).is_ok());
        needed.replace(&old, 1001);
        assert!(needed.check_with(disk_of).is_err());
    }

    #[test]
    fn the_real_disk_answers() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("not/there/yet");
        assert!(check_space(&missing, 1).is_ok());
        let error = check_space(&missing, u64::MAX).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
        assert!(error.to_string().ends_with(" free"), "{error}");
    }

    #[test]
    fn sizes_are_readable() {
        assert_eq!(size(0), "0.0 MiB");
        assert_eq!(size(1_610_612_736), "1.5 GiB");
    }
}
