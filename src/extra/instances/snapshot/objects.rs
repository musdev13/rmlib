//! Files stored once by their SHA-256.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::error::SnapshotError;

pub(super) struct Objects(pub PathBuf);

/// Copies `from` into `to`, returning the SHA-256 and size of what passed through.
fn pipe(from: &mut impl Read, to: &mut impl Write) -> std::io::Result<(String, u64)> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut size = 0;
    loop {
        let count = match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        hasher.update(&buffer[..count]);
        to.write_all(&buffer[..count])?;
        size += count as u64;
    }
    let hash = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok((hash, size))
}

pub(super) fn hash_file(path: &Path) -> std::io::Result<(String, u64)> {
    pipe(&mut std::fs::File::open(path)?, &mut std::io::sink())
}

impl Objects {
    fn path(&self, hash: &str) -> Option<PathBuf> {
        (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| self.0.join(&hash[..2]).join(hash))
    }

    /// Whether the object is present and undamaged.
    pub fn verify(&self, hash: &str) -> bool {
        self.path(hash)
            .and_then(|path| hash_file(&path).ok())
            .is_some_and(|(actual, _)| actual == hash)
    }

    /// Stores a file; a damaged object with the same name is replaced.
    pub fn put(&self, file: &Path) -> Result<(String, u64), SnapshotError> {
        let (hash, size) = hash_file(file).map_err(SnapshotError::io(file))?;
        if self.verify(&hash) {
            return Ok((hash, size));
        }
        std::fs::create_dir_all(&self.0).map_err(SnapshotError::io(&self.0))?;
        let mut temp =
            tempfile::NamedTempFile::new_in(&self.0).map_err(SnapshotError::io(&self.0))?;
        let mut source = std::fs::File::open(file).map_err(SnapshotError::io(file))?;
        // The name is that of the copied bytes, even if the file changes meanwhile
        let (hash, size) =
            pipe(&mut source, temp.as_file_mut()).map_err(SnapshotError::io(file))?;
        temp.as_file()
            .sync_all()
            .map_err(SnapshotError::io(&self.0))?;
        let path = self
            .path(&hash)
            .ok_or_else(|| SnapshotError::invalid(file, "bad digest"))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(SnapshotError::io(parent))?;
        }
        temp.persist(&path)
            .map_err(|e| e.error)
            .map_err(SnapshotError::io(&path))?;
        Ok((hash, size))
    }

    /// Writes the object to `target` through a temporary file next to it, so a
    /// link or hard link at `target` is replaced and never written through.
    pub fn extract(&self, hash: &str, target: &Path) -> Result<(), SnapshotError> {
        let path = self
            .path(hash)
            .ok_or_else(|| SnapshotError::invalid(target, "bad digest"))?;
        let parent = target.parent().unwrap_or_else(|| Path::new("."));
        let mut builder = tempfile::Builder::new();
        builder.prefix(".rml-tmp-");
        // An ordinary file, not a private temporary one
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o666));
        }
        let mut temp = builder
            .tempfile_in(parent)
            .map_err(SnapshotError::io(parent))?;
        let mut source = std::fs::File::open(&path).map_err(SnapshotError::io(&path))?;
        let (actual, _) =
            pipe(&mut source, temp.as_file_mut()).map_err(SnapshotError::io(target))?;
        if actual != hash {
            return Err(SnapshotError::invalid(&path, "damaged object"));
        }
        temp.as_file()
            .sync_all()
            .map_err(SnapshotError::io(target))?;
        temp.persist(target)
            .map_err(|e| e.error)
            .map_err(SnapshotError::io(target))?;
        Ok(())
    }
}
