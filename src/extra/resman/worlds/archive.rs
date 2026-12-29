//! The zip format of a world backup: a manifest, the files under `world/`, and those
//! of the folders beside it, see [`SIBLINGS`].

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
use super::progress::Work;

pub(super) const MANIFEST: &str = "rml-backup.json";
const PREFIX: &str = "world/";
/// Servers made from Bukkit keep the Nether and the End of `world` in folders beside
/// it: what is added to its name, and where they are in the archive.
pub(super) const SIBLINGS: [(&str, &str); 2] = [("_nether", "nether/"), ("_the_end", "the_end/")];
pub(super) const SESSION_LOCK: &str = "session.lock";
const FORMAT: u32 = 1;
const MANIFEST_LIMIT: u64 = 64 * 1024;
pub(super) const MAX_ENTRIES: usize = 1_000_000;
pub(super) const MAX_BYTES: u64 = 256 << 30;
pub(super) const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Manifest {
    format: u32,
    pub world: String,
    pub created_ms: u64,
    pub reason: BackupReason,
    pub fingerprint: String,
    files: u64,
    pub bytes: u64,
    /// The [`SIBLINGS`] there were, by what they add to the name. `None` if nobody
    /// looked for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub siblings: Option<Vec<String>>,
    /// The fingerprint without them, if there were any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world_fingerprint: Option<String>,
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
            siblings: tree.siblings.clone(),
            world_fingerprint: tree
                .siblings
                .as_ref()
                .filter(|found| !found.is_empty())
                .map(|_| tree.fingerprint_of(|name| name.starts_with(PREFIX))),
        }
    }
}

struct Entry {
    /// Path in the archive.
    name: String,
    path: PathBuf,
    dir: bool,
    size: u64,
    modified: u128,
}

/// The files of a world as they are now.
pub(super) struct Tree {
    entries: Vec<Entry>,
    siblings: Option<Vec<String>>,
    /// Links and special files, which are not backed up.
    pub skipped: Vec<PathBuf>,
}

impl Tree {
    /// With `siblings` also the folders beside it, as far as there are any. With `exact`
    /// every file is asked, which takes longer: on Windows a folder has old sizes and
    /// times of files that are open.
    pub(super) fn read(world: &Path, siblings: bool, exact: bool) -> Result<Self, WorldError> {
        let found = |(suffix, _): &(&str, &str)| sibling(world, suffix).is_dir();
        let beside: Vec<_> = SIBLINGS
            .into_iter()
            .filter(|s| siblings && found(s))
            .collect();
        let mut tree = Tree {
            entries: Vec::new(),
            siblings: siblings.then(|| beside.iter().map(|(s, _)| s.to_string()).collect()),
            skipped: Vec::new(),
        };
        // What is beside it can be left when the world itself is gone
        if beside.is_empty() || world.is_dir() {
            tree.walk(world, PREFIX, 0, exact)?;
        }
        for (suffix, prefix) in beside {
            tree.walk(&sibling(world, suffix), prefix, 0, exact)?;
        }
        tree.entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(tree)
    }

    fn walk(
        &mut self,
        dir: &Path,
        prefix: &str,
        depth: usize,
        exact: bool,
    ) -> Result<(), WorldError> {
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
            let metadata = match exact {
                true => path.symlink_metadata(),
                false => entry.metadata(),
            }
            .map_err(WorldError::io(&path))?;
            let name = format!("{prefix}{file_name}");
            if metadata.is_dir() {
                self.walk(&path, &format!("{name}/"), depth + 1, exact)?;
                self.entries.push(Entry {
                    name,
                    path,
                    dir: true,
                    size: 0,
                    modified: 0,
                });
            } else if metadata.is_file() {
                self.entries.push(Entry {
                    name,
                    path,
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

    /// Writes the files into `into`, each folder of the archive in one of its own.
    pub(super) fn copy_into(&self, into: &Path) -> Result<(), WorldError> {
        if self.entries.len() > MAX_ENTRIES || self.bytes() > MAX_BYTES {
            return Err(WorldError::Io {
                path: into.to_path_buf(),
                source: std::io::Error::other("the world is too large"),
            });
        }
        for entry in &self.entries {
            let target = into.join(&entry.name);
            if entry.dir {
                std::fs::create_dir_all(&target).map_err(WorldError::io(&target))?;
                continue;
            }
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(WorldError::io(parent))?;
            }
            std::fs::copy(&entry.path, &target).map_err(WorldError::io(&entry.path))?;
        }
        Ok(())
    }

    pub(super) fn bytes(&self) -> u64 {
        self.entries.iter().map(|e| e.size).sum()
    }

    /// Changes with any change of a name, size or modification time.
    pub(super) fn fingerprint(&self) -> String {
        self.fingerprint_of(|_| true)
    }

    fn fingerprint_of(&self, wanted: impl Fn(&str) -> bool) -> String {
        let mut hasher = Sha256::new();
        for e in self.entries.iter().filter(|e| wanted(&e.name)) {
            // Older backups have the names without the folder. No name in a world
            // begins with `/`
            let name = match e.name.strip_prefix(PREFIX) {
                Some(name) => name.to_string(),
                None => format!("/{}", e.name),
            };
            hasher.update(format!("{name}\0{}\0{}\0{}\n", e.dir, e.size, e.modified));
        }
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

/// `world_nether` for `world`.
pub(super) fn sibling(world: &Path, suffix: &str) -> PathBuf {
    let mut name = world.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    world.with_file_name(name)
}

pub(super) fn write(
    tree: &Tree,
    manifest: &Manifest,
    out: &mut File,
    path: &Path,
    work: &Work<'_>,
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
        let name = entry.name.as_str();
        if entry.dir {
            zip.add_directory(name, options).map_err(zip_error)?;
            continue;
        }
        let source = &entry.path;
        let mut file = File::open(source).map_err(WorldError::io(source))?;
        zip.start_file(name, options.large_file(entry.size >= 0xF000_0000))
            .map_err(zip_error)?;
        let read = copy(&mut file, &mut zip, work).map_err(|e| match e {
            CopyError::Read(e) | CopyError::Write(e) => WorldError::io(source)(e),
            CopyError::Cancelled(e) => e,
        })?;
        if read != entry.size {
            return Err(WorldError::Changed(manifest.world.clone()));
        }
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
    let known = |suffix: &String| SIBLINGS.iter().any(|(known, _)| known == suffix);
    if !manifest.siblings.iter().flatten().all(known) {
        return Err(WorldError::corrupt(path, "made by a newer rml"));
    }
    Ok(manifest)
}

pub(super) fn read_manifest(path: &Path) -> Result<Manifest, WorldError> {
    manifest_of(&mut open(path)?, path)
}

/// Bytes of the world once unpacked, as far as the archive can be believed.
pub(super) fn unpacked_size(path: &Path) -> Result<u64, WorldError> {
    let bytes = read_manifest(path)?.bytes;
    if bytes > MAX_BYTES {
        return Err(WorldError::corrupt(path, "too large"));
    }
    Ok(bytes)
}

/// `name` without a `/` at its end, if it is below a folder that the manifest names
/// and cannot lead anywhere else.
fn safe_name<'a>(name: &'a str, manifest: &Manifest) -> Option<&'a str> {
    let siblings = SIBLINGS.iter().filter(|(suffix, _)| {
        let mut there = manifest.siblings.iter().flatten();
        there.any(|sibling| sibling == suffix)
    });
    let prefix = siblings
        .map(|(_, prefix)| *prefix)
        .chain([PREFIX])
        .find(|prefix| name.starts_with(prefix))?;
    let whole = name.strip_suffix('/').unwrap_or(name);
    let rest = whole.get(prefix.len()..)?;
    let safe = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && !part.contains(['\\', '\0'])
            && !(cfg!(windows) && part.contains(':'))
    };
    rest.split('/').all(safe).then_some(whole)
}

/// The folder in the archive of what adds `suffix` to the name; none for the world.
pub(super) fn part(suffix: &str) -> &'static str {
    let found = SIBLINGS.iter().find(|(known, _)| *known == suffix);
    found.map_or(PREFIX, |(_, prefix)| prefix)
}

enum CopyError {
    /// The archive is at fault.
    Read(std::io::Error),
    /// The disk is at fault.
    Write(std::io::Error),
    Cancelled(WorldError),
}

fn copy(from: &mut impl Read, to: &mut impl Write, work: &Work<'_>) -> Result<u64, CopyError> {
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
        work.advance(n as u64).map_err(CopyError::Cancelled)?;
    }
}

/// Reads every entry: names and sizes are checked, and so is every CRC. With `into`
/// the files are written there, each folder of the archive in one of its own; `into`
/// must be an empty directory.
pub(super) fn check(
    path: &Path,
    into: Option<&Path>,
    work: &Work<'_>,
) -> Result<Manifest, WorldError> {
    let mut zip = open(path)?;
    let manifest = manifest_of(&mut zip, path)?;
    let corrupt = |reason: String| WorldError::corrupt(path, reason);
    if zip.len() > MAX_ENTRIES || manifest.bytes > MAX_BYTES {
        return Err(corrupt("too large".into()));
    }
    if let Some(into) = into {
        // Also those that are empty
        let there = manifest.siblings.iter().flatten();
        for suffix in there.map(String::as_str).chain([""]) {
            let dir = into.join(part(suffix));
            std::fs::create_dir(&dir).map_err(WorldError::io(&dir))?;
        }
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
        let Some(relative) = safe_name(&name, &manifest) else {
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
                let read = copy(&mut limited, &mut file, work).map_err(|e| match e {
                    CopyError::Read(e) => corrupt(format!("{name:?}: {e}")),
                    CopyError::Write(e) => WorldError::io(&target)(e),
                    CopyError::Cancelled(e) => e,
                })?;
                file.sync_all().map_err(WorldError::io(&target))?;
                read
            }
            None => copy(&mut limited, &mut std::io::sink(), work).map_err(|e| match e {
                CopyError::Read(e) | CopyError::Write(e) => corrupt(format!("{name:?}: {e}")),
                CopyError::Cancelled(e) => e,
            })?,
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
