//! Renaming directories that something else may be reading.

use std::io::{Error, Result};
use std::path::Path;
use std::time::{Duration, Instant};

/// How long another reader is waited for.
const PATIENCE: Duration = Duration::from_secs(3);

/// Windows refuses to rename a directory while any file in it is open, be it by a
/// virus scanner or by a page that shows it. Most let go of it at once.
pub(crate) fn rename_dir(from: &Path, to: &Path) -> Result<()> {
    patiently(|| std::fs::rename(from, to), busy, PATIENCE)
}

fn busy(error: &Error) -> bool {
    // Access denied, sharing violation, lock violation
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33))
}

fn patiently(
    work: impl Fn() -> Result<()>,
    again: impl Fn(&Error) -> bool,
    patience: Duration,
) -> Result<()> {
    let start = Instant::now();
    loop {
        match work() {
            Err(e) if again(&e) && start.elapsed() < patience => {
                std::thread::sleep(Duration::from_millis(50));
            }
            done => return done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_busy_is_tried_again() {
        let tries = std::cell::Cell::new(0);
        let work = || {
            tries.set(tries.get() + 1);
            if tries.get() < 3 {
                return Err(Error::from_raw_os_error(32));
            }
            Ok(())
        };
        patiently(work, |_| true, PATIENCE).unwrap();
        assert_eq!(tries.get(), 3);
        tries.set(0);
        assert!(patiently(work, |_| false, PATIENCE).is_err());
        assert_eq!(tries.get(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn a_directory_is_renamed_when_its_reader_is_done() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("from");
        std::fs::create_dir(&from).unwrap();
        std::fs::write(from.join("file"), "x").unwrap();
        let open = std::fs::File::open(from.join("file")).unwrap();
        let reader = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            drop(open);
        });
        rename_dir(&from, &dir.path().join("to")).unwrap();
        reader.join().unwrap();
        assert!(dir.path().join("to/file").is_file());
    }
}
