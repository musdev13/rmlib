//! Screenshots of a game directory: listing and removing them.
//!
//! They are the PNG and JPEG files in `<game dir>/screenshots`. Only regular
//! files count: a link is never followed or removed.

mod error;

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[cfg(feature = "instances")]
use crate::extra::instances::Instance;

pub use error::ScreenshotError;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Screenshot {
    /// The file name in `screenshots`.
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

/// The screenshots of one game directory.
#[derive(Debug, Clone)]
pub struct Screenshots {
    dir: PathBuf,
}

fn is_picture(name: &str) -> bool {
    Path::new(name).extension().is_some_and(|extension| {
        ["png", "jpg", "jpeg"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

/// A plain name of a picture, not a path.
fn check_name(name: &str) -> Result<(), ScreenshotError> {
    let one_part = !name.contains(['/', '\\', '\0']) && !(cfg!(windows) && name.contains(':'));
    // `.` and `..` have no extension
    if one_part && is_picture(name) {
        Ok(())
    } else {
        Err(ScreenshotError::InvalidName(name.to_string()))
    }
}

impl Screenshots {
    /// The screenshots in `<game_dir>/screenshots`.
    pub fn at(game_dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: game_dir.into().join("screenshots"),
        }
    }

    #[cfg(feature = "instances")]
    pub fn of(instance: &Instance) -> Self {
        Self::at(&instance.dir)
    }

    /// The `screenshots` directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Newest first. Without the directory there are none.
    pub fn list(&self) -> Result<Vec<Screenshot>, ScreenshotError> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(ScreenshotError::io(&self.dir)(e)),
        };
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry.map_err(ScreenshotError::io(&self.dir))?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if check_name(&name).is_err() {
                continue;
            }
            // One that has just gone is not an error
            match self.find(&name) {
                Ok(screenshot) => found.push(screenshot),
                Err(ScreenshotError::NotFound(_) | ScreenshotError::NotRegular(_)) => {}
                Err(e) => return Err(e),
            }
        }
        found.sort_by(|a, b| (b.modified, &b.name).cmp(&(a.modified, &a.name)));
        Ok(found)
    }

    /// The screenshot of this file name.
    pub fn find(&self, name: &str) -> Result<Screenshot, ScreenshotError> {
        check_name(name)?;
        let path = self.dir.join(name);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Err(ScreenshotError::NotFound(name.to_string()));
            }
            Err(e) => return Err(ScreenshotError::io(&path)(e)),
        };
        if !metadata.is_file() {
            return Err(ScreenshotError::NotRegular(path));
        }
        Ok(Screenshot {
            name: name.to_string(),
            size: metadata.len(),
            modified: metadata.modified().ok(),
            path,
        })
    }

    /// Deletes these for good. Nothing is deleted if one of the names is bad.
    pub fn remove<S: AsRef<str>>(&self, names: &[S]) -> Result<Vec<Screenshot>, ScreenshotError> {
        let mut found: Vec<Screenshot> = Vec::new();
        for name in names {
            let screenshot = self.find(name.as_ref())?;
            if !found.contains(&screenshot) {
                found.push(screenshot);
            }
        }
        for screenshot in &found {
            fs::remove_file(&screenshot.path).map_err(ScreenshotError::io(&screenshot.path))?;
        }
        Ok(found)
    }
}
