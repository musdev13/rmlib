#![cfg(feature = "resman-screenshots")]

mod common;

use std::fs::{self, File};
use std::time::{Duration, SystemTime};

use common::TempDir;
use rmlib::extra::resman::screenshots::{ScreenshotError, Screenshots};

fn shot(tmp: &TempDir, name: &str, age: u64) {
    tmp.write(&format!("screenshots/{name}"), b"picture");
    let time = SystemTime::now() - Duration::from_secs(age);
    let file = File::options()
        .write(true)
        .open(tmp.join(&format!("screenshots/{name}")))
        .unwrap();
    file.set_modified(time).unwrap();
}

fn names(screenshots: &Screenshots) -> Vec<String> {
    let list = screenshots.list().unwrap();
    list.into_iter().map(|s| s.name).collect()
}

#[test]
fn a_missing_directory_is_an_empty_list() {
    let tmp = TempDir::new("screenshots");
    let screenshots = Screenshots::at(tmp.join("nowhere"));
    assert!(screenshots.list().unwrap().is_empty());
}

#[test]
fn pictures_are_listed_newest_first() {
    let tmp = TempDir::new("screenshots");
    shot(&tmp, "old.png", 300);
    shot(&tmp, "new.JPG", 10);
    shot(&tmp, "middle.jpeg", 100);
    shot(&tmp, "notes.txt", 0);
    fs::create_dir_all(tmp.join("screenshots/folder.png")).unwrap();
    let screenshots = Screenshots::at(tmp.join(""));
    assert_eq!(names(&screenshots), ["new.JPG", "middle.jpeg", "old.png"]);
    let found = screenshots.find("old.png").unwrap();
    assert_eq!(found.size, 7);
    assert_eq!(found.path, tmp.join("screenshots/old.png"));
    assert!(found.modified.is_some());
}

#[test]
fn only_plain_names_in_the_directory_are_removed() {
    let tmp = TempDir::new("screenshots");
    shot(&tmp, "a.png", 0);
    shot(&tmp, "b.png", 0);
    tmp.write("outside.png", b"keep");
    let screenshots = Screenshots::at(tmp.join(""));
    for name in ["../outside.png", "..", "", "sub/a.png", "a.txt", "a\\b.png"] {
        assert!(
            matches!(
                screenshots.remove(&[name]),
                Err(ScreenshotError::InvalidName(_))
            ),
            "{name}"
        );
    }
    let absolute = tmp.join("outside.png");
    assert!(screenshots.remove(&[absolute.to_str().unwrap()]).is_err());
    // One bad name keeps the others
    assert!(matches!(
        screenshots.remove(&["a.png", "gone.png"]),
        Err(ScreenshotError::NotFound(_))
    ));
    assert_eq!(names(&screenshots).len(), 2);
    let removed = screenshots.remove(&["a.png", "a.png"]).unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!(names(&screenshots), ["b.png"]);
    assert!(tmp.join("outside.png").is_file());
}

#[cfg(unix)]
#[test]
fn links_are_neither_listed_nor_removed() {
    let tmp = TempDir::new("screenshots");
    tmp.write("outside.png", b"keep");
    fs::create_dir_all(tmp.join("screenshots")).unwrap();
    std::os::unix::fs::symlink(tmp.join("outside.png"), tmp.join("screenshots/link.png")).unwrap();
    let screenshots = Screenshots::at(tmp.join(""));
    assert!(screenshots.list().unwrap().is_empty());
    assert!(matches!(
        screenshots.remove(&["link.png"]),
        Err(ScreenshotError::NotRegular(_))
    ));
    assert!(tmp.join("outside.png").is_file());
    assert!(tmp.join("screenshots/link.png").is_symlink());
}
