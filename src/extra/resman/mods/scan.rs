use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::dto::ModInfo;
use super::error::ModError;
use super::parse::analyze_jar;

pub fn mods_dir(game_path: &Path) -> PathBuf {
    game_path.join("mods")
}

/// Copies the `.jar` at `source` into `dir`, the mods of an instance or a server.
/// An existing file, enabled or not, is not replaced.
pub fn add(source: &Path, dir: &Path) -> Result<PathBuf, ModError> {
    Ok(crate::extra::resman::add::add_file(source, dir, "jar")?)
}

pub fn scan_dir(mods_dir: &Path) -> Result<Vec<ModInfo>, ModError> {
    if !mods_dir.exists() {
        return Ok(Vec::new());
    }
    let mut jars = Vec::new();
    for entry in std::fs::read_dir(mods_dir)? {
        let path = entry?.path();
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let is_jar = name.ends_with(".jar") || name.ends_with(".jar.disabled");
        if is_jar && path.is_file() {
            jars.push(path);
        }
    }
    let mut out = read_all(&jars);
    out.sort_by_key(|a| a.filename.to_lowercase());
    Ok(out)
}

/// Reads the files in a few threads, each taking the next one that is left.
fn read_all(jars: &[PathBuf]) -> Vec<ModInfo> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let threads = cores.min(8).min(jars.len());
    if threads < 2 {
        return jars.iter().map(|path| read(path)).collect();
    }
    let next = AtomicUsize::new(0);
    let work = || {
        let mut read_here = Vec::new();
        while let Some(path) = jars.get(next.fetch_add(1, Ordering::Relaxed)) {
            read_here.push(read(path));
        }
        read_here
    };
    std::thread::scope(|scope| {
        let all: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        let joined = all.into_iter().map(|thread| {
            let panicked = |panic| std::panic::resume_unwind(panic);
            thread.join().unwrap_or_else(panicked)
        });
        joined.flatten().collect()
    })
}

/// What the file says about itself; of one that cannot be read, its name and size.
fn read(path: &Path) -> ModInfo {
    analyze_jar(path).unwrap_or_else(|_| {
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        ModInfo {
            path: path.to_path_buf(),
            filename: name.strip_suffix(".disabled").unwrap_or(name).to_string(),
            enabled: !name.ends_with(".disabled"),
            size: path.symlink_metadata().map_or(0, |m| m.len()),
            ..Default::default()
        }
    })
}

pub fn scan(game_path: &Path) -> Result<Vec<ModInfo>, ModError> {
    scan_dir(&mods_dir(game_path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_is_read_once_and_in_order() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..40 {
            let end = if n % 2 == 0 { "" } else { ".disabled" };
            std::fs::write(dir.path().join(format!("m{n:02}.jar{end}")), "no archive").unwrap();
        }
        std::fs::write(dir.path().join("notes.txt"), "").unwrap();
        std::fs::create_dir(dir.path().join("folder.jar")).unwrap();
        let found = scan_dir(dir.path()).unwrap();
        let names: Vec<_> = found.iter().map(|m| m.filename.clone()).collect();
        let wanted: Vec<_> = (0..40).map(|n| format!("m{n:02}.jar")).collect();
        assert_eq!(names, wanted);
        for (n, info) in found.iter().enumerate() {
            assert_eq!((info.enabled, info.size), (n % 2 == 0, 10));
        }
    }
}
