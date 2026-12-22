use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::error::ModError;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModLock {
    pub schema_version: u32,
    pub entries: Vec<ModLockEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModLockEntry {
    pub filename: String,
    pub sha1: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModLockReport {
    pub missing: Vec<String>,
    pub changed: Vec<String>,
    pub extra: Vec<String>,
}

impl ModLockReport {
    pub fn is_clean(&self) -> bool {
        self.missing.is_empty() && self.changed.is_empty() && self.extra.is_empty()
    }
}

fn is_mod_file(name: &str) -> bool {
    name.ends_with(".jar") || name.ends_with(".jar.disabled")
}

fn file_sha1(path: &Path) -> Result<String, ModError> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha1::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = std::io::Read::read(&mut file, &mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

pub fn create_lock(mods_dir: &Path) -> Result<ModLock, ModError> {
    let mut entries = Vec::new();
    if mods_dir.exists() {
        for item in std::fs::read_dir(mods_dir)? {
            let item = item?;
            let path = item.path();
            let Some(filename) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !item.file_type()?.is_file() || !is_mod_file(filename) {
                continue;
            }
            let info = super::parse::analyze_jar(&path).ok();
            entries.push(ModLockEntry {
                filename: filename.to_string(),
                sha1: file_sha1(&path)?,
                enabled: !filename.ends_with(".disabled"),
                id: info.as_ref().and_then(|i| i.id.clone()),
                version: info.as_ref().and_then(|i| i.version.clone()),
            });
        }
    }
    entries.sort_by(|a, b| a.filename.cmp(&b.filename));
    Ok(ModLock {
        schema_version: 1,
        entries,
    })
}

pub fn save_lock(path: &Path, lock: &ModLock) -> Result<(), ModError> {
    let text = serde_json::to_vec_pretty(lock)?;
    musutils::fs::write_atomic(path, text)?;
    Ok(())
}

pub fn load_lock(path: &Path) -> Result<ModLock, ModError> {
    let lock: ModLock = serde_json::from_slice(&std::fs::read(path)?)?;
    if lock.schema_version != 1 {
        return Err(ModError::InvalidArgument(format!(
            "unsupported mod lock schema version: {}",
            lock.schema_version
        )));
    }
    if lock
        .entries
        .iter()
        .any(|e| !crate::core::safe_name(&e.filename) || !is_mod_file(&e.filename))
    {
        return Err(ModError::InvalidArgument(
            "mod lock contains an unsafe filename".into(),
        ));
    }
    Ok(lock)
}

pub fn verify_lock(mods_dir: &Path, lock: &ModLock) -> Result<ModLockReport, ModError> {
    let mut report = ModLockReport {
        missing: Vec::new(),
        changed: Vec::new(),
        extra: Vec::new(),
    };
    let mut expected = HashSet::new();
    for entry in &lock.entries {
        if !crate::core::safe_name(&entry.filename) || !is_mod_file(&entry.filename) {
            return Err(ModError::InvalidArgument(
                "mod lock contains an unsafe filename".into(),
            ));
        }
        expected.insert(entry.filename.clone());
        let path = mods_dir.join(&entry.filename);
        if !path.is_file() || path.is_symlink() {
            report.missing.push(entry.filename.clone());
        } else if !file_sha1(&path)?.eq_ignore_ascii_case(&entry.sha1) {
            report.changed.push(entry.filename.clone());
        }
    }
    if mods_dir.exists() {
        for item in std::fs::read_dir(mods_dir)? {
            let item = item?;
            let path: PathBuf = item.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if item.file_type()?.is_file() && is_mod_file(name) && !expected.contains(name) {
                report.extra.push(name.to_string());
            }
        }
    }
    report.missing.sort();
    report.changed.sort();
    report.extra.sort();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_report_detects_missing_changed_and_extra_files() {
        let dir = tempfile::tempdir().unwrap();
        let mods = dir.path().join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("changed.jar"), b"old").unwrap();
        std::fs::write(mods.join("extra.jar"), b"extra").unwrap();
        let lock = ModLock {
            schema_version: 1,
            entries: vec![
                ModLockEntry {
                    filename: "changed.jar".into(),
                    sha1: Sha1::digest(b"before")
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect(),
                    enabled: true,
                    id: None,
                    version: None,
                },
                ModLockEntry {
                    filename: "missing.jar".into(),
                    sha1: "00".repeat(20),
                    enabled: true,
                    id: None,
                    version: None,
                },
            ],
        };
        let report = verify_lock(&mods, &lock).unwrap();
        assert_eq!(report.missing, vec!["missing.jar"]);
        assert_eq!(report.changed, vec!["changed.jar"]);
        assert_eq!(report.extra, vec!["extra.jar"]);
        assert!(!report.is_clean());
    }

    #[test]
    fn lock_round_trip_and_clean_verification() {
        let dir = tempfile::tempdir().unwrap();
        let mods = dir.path().join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("sample.jar.disabled"), b"sample").unwrap();
        let lock = create_lock(&mods).unwrap();
        let lock_path = dir.path().join("rml-mods.lock.json");
        save_lock(&lock_path, &lock).unwrap();
        let loaded = load_lock(&lock_path).unwrap();
        assert_eq!(lock, loaded);
        assert!(verify_lock(&mods, &loaded).unwrap().is_clean());
    }
}
