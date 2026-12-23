//! The zip format of a world backup: a manifest and the files under `world/`.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::backup::BackupReason;
use super::error::WorldError;

const MANIFEST: &str = "rml-backup.json";
const PREFIX: &str = "world/";
const SESSION_LOCK: &str = "session.lock";
const FORMAT: u32 = 1;
const MANIFEST_LIMIT: u64 = 64 * 1024;
const MAX_ENTRIES: usize = 1_000_000;
const MAX_BYTES: u64 = 256 << 30;
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Manifest {
    format: u32,
    pub world: String,
    pub created_ms: u64,
    pub reason: BackupReason,
    pub fingerprint: String,
    files: u64,
    pub bytes: u64,
}

impl Manifest {
    pub(super) fn new(world: &str, created_ms: u64, reason: BackupReason, tree: &Tree) -> Self {
        Self {
            format: FORMAT,
            world: world.to_string(),
            created_ms,
            reason,
            fingerprint: tree.fingerprint(),
            files: tree.entries.iter().filter(|e| !e.dir).count() as u64,
            bytes: tree.bytes(),
        }
    }
}

struct Entry {
    /// Relative path with `/`.
    name: String,
    dir: bool,
    size: u64,
    modified: u128,
}

/// The files of a world as they are now.
pub(super) struct Tree {
    entries: Vec<Entry>,
    /// Links and special files, which are not backed up.
    pub skipped: Vec<PathBuf>,
}

impl Tree {
    pub(super) fn read(world: &Path) -> Result<Self, WorldError> {
        let mut tree = Tree {
            entries: Vec::new(),
            skipped: Vec::new(),
        };
        tree.walk(world, "", 0)?;
        tree.entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(tree)
    }

    fn walk(&mut self, dir: &Path, prefix: &str, depth: usize) -> Result<(), WorldError> {
        if depth > MAX_DEPTH {
            return Err(WorldError::Io {
                path: dir.to_path_buf(),
                source: std::io::Error::other("folders are nested too deeply"),
            });
        }
        for entry in std::fs::read_dir(dir).map_err(WorldError::io(dir))? {
            let entry = entry.map_err(WorldError::io(dir))?;
            let path = entry.path();
            let Ok(file_name) = entry.file_name().into_string() else {
                // Left out silently the backup would look complete
                return Err(WorldError::Io {
                    path,
                    source: std::io::Error::other("the file name is not valid Unicode"),
                });
            };
            if depth == 0 && file_name == SESSION_LOCK {
                continue;
            }
            let metadata = entry.metadata().map_err(WorldError::io(&path))?;
            let name = format!("{prefix}{file_name}");
            if metadata.is_dir() {
                self.walk(&path, &format!("{name}/"), depth + 1)?;
                self.entries.push(Entry {
                    name,
                    dir: true,
                    size: 0,
                    modified: 0,
                });
            } else if metadata.is_file() {
                self.entries.push(Entry {
                    name,
                    dir: false,
                    size: metadata.len(),
                    modified: metadata
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_nanos()),
                });
            } else {
                self.skipped.push(path);
            }
        }
        Ok(())
    }

    pub(super) fn bytes(&self) -> u64 {
        self.entries.iter().map(|e| e.size).sum()
    }

    /// Changes with any change of a name, size or modification time.
    pub(super) fn fingerprint(&self) -> String {
        let mut hasher = Sha256::new();
        for e in &self.entries {
            hasher.update(format!(
                "{}\0{}\0{}\0{}\n",
                e.name, e.dir, e.size, e.modified
            ));
        }
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

pub(super) fn write(
    world: &Path,
    tree: &Tree,
    manifest: &Manifest,
    out: &mut File,
    path: &Path,
) -> Result<(), WorldError> {
    let zip_error = |e: zip::result::ZipError| WorldError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::other(e),
    };
    // Region files are compressed already: the fastest level
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(1));
    let mut zip = ZipWriter::new(out);
    zip.start_file(MANIFEST, options).map_err(zip_error)?;
    serde_json::to_writer(&mut zip, manifest)
        .map_err(|e| WorldError::io(path)(std::io::Error::other(e)))?;
    for entry in &tree.entries {
        let name = format!("{PREFIX}{}", entry.name);
        if entry.dir {
            zip.add_directory(name, options).map_err(zip_error)?;
            continue;
        }
        let source = world.join(&entry.name);
        let mut file = File::open(&source).map_err(WorldError::io(&source))?;
        zip.start_file(name, options.large_file(entry.size >= 0xF000_0000))
            .map_err(zip_error)?;
        std::io::copy(&mut file, &mut zip).map_err(WorldError::io(&source))?;
    }
    zip.finish()
        .map_err(zip_error)?
        .flush()
        .map_err(WorldError::io(path))
}

fn open(path: &Path) -> Result<ZipArchive<File>, WorldError> {
    let file = File::open(path).map_err(WorldError::io(path))?;
    ZipArchive::new(file).map_err(|e| WorldError::corrupt(path, e))
}

fn manifest_of(zip: &mut ZipArchive<File>, path: &Path) -> Result<Manifest, WorldError> {
    let entry = zip
        .by_name(MANIFEST)
        .map_err(|e| WorldError::corrupt(path, e))?;
    let mut bytes = Vec::new();
    entry
        .take(MANIFEST_LIMIT)
        .read_to_end(&mut bytes)
        .map_err(|e| WorldError::corrupt(path, e))?;
    let manifest: Manifest =
        serde_json::from_slice(&bytes).map_err(|e| WorldError::corrupt(path, e))?;
    if manifest.format != FORMAT {
        return Err(WorldError::corrupt(path, "made by a newer rml"));
    }
    Ok(manifest)
}

pub(super) fn read_manifest(path: &Path) -> Result<Manifest, WorldError> {
    manifest_of(&mut open(path)?, path)
}

/// The path below `world/`, if it cannot lead anywhere else.
fn safe_name(name: &str) -> Option<&str> {
    let rest = name.strip_prefix(PREFIX)?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let safe = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && !part.contains(['\\', '\0'])
            && !(cfg!(windows) && part.contains(':'))
    };
    rest.split('/').all(safe).then_some(rest)
}

enum CopyError {
    /// The archive is at fault.
    Read(std::io::Error),
    /// The disk is at fault.
    Write(std::io::Error),
}

fn copy(from: &mut impl Read, to: &mut impl Write) -> Result<u64, CopyError> {
    let mut buffer = vec![0; 64 * 1024];
    let mut total = 0;
    loop {
        let n = match from.read(&mut buffer) {
            Ok(0) => return Ok(total),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(CopyError::Read(e)),
        };
        to.write_all(&buffer[..n]).map_err(CopyError::Write)?;
        total += n as u64;
    }
}

/// Reads every entry: names and sizes are checked, and so is every CRC. With `into`
/// the files are written there; `into` must be an empty directory.
pub(super) fn check(path: &Path, into: Option<&Path>) -> Result<Manifest, WorldError> {
    let mut zip = open(path)?;
    let manifest = manifest_of(&mut zip, path)?;
    let corrupt = |reason: String| WorldError::corrupt(path, reason);
    if zip.len() > MAX_ENTRIES || manifest.bytes > MAX_BYTES {
        return Err(corrupt("too large".into()));
    }
    let (mut files, mut bytes) = (0u64, 0u64);
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(|e| corrupt(e.to_string()))?;
        let name = entry
            .name()
            .map_err(|e| corrupt(e.to_string()))?
            .into_owned();
        if name == MANIFEST {
            continue;
        }
        if entry.is_symlink() {
            return Err(corrupt(format!("{name:?} is a link")));
        }
        let Some(relative) = safe_name(&name) else {
            return Err(corrupt(format!("unsafe path {name:?}")));
        };
        let target = into.map(|dir| dir.join(relative));
        if entry.is_dir() {
            if let Some(target) = target {
                std::fs::create_dir_all(&target).map_err(WorldError::io(&target))?;
            }
            continue;
        }
        let size = entry.size();
        files += 1;
        bytes = bytes.saturating_add(size);
        if bytes > manifest.bytes {
            return Err(corrupt("more data than the manifest names".into()));
        }
        // One byte more than declared shows a size that lies
        let mut limited = entry.take(size + 1);
        let read = match target {
            Some(target) => {
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent).map_err(WorldError::io(parent))?;
                }
                let mut file = File::create_new(&target).map_err(WorldError::io(&target))?;
                let read = copy(&mut limited, &mut file).map_err(|e| match e {
                    CopyError::Read(e) => corrupt(format!("{name:?}: {e}")),
                    CopyError::Write(e) => WorldError::io(&target)(e),
                })?;
                file.sync_all().map_err(WorldError::io(&target))?;
                read
            }
            None => std::io::copy(&mut limited, &mut std::io::sink())
                .map_err(|e| corrupt(format!("{name:?}: {e}")))?,
        };
        if read != size {
            return Err(corrupt(format!("{name:?} has the wrong size")));
        }
    }
    if (files, bytes) != (manifest.files, manifest.bytes) {
        return Err(corrupt("files are missing".into()));
    }
    Ok(manifest)
}
