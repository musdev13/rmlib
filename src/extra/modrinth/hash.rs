use std::path::Path;

use sha1::Digest as _;
use sha2::Digest as _;

use super::error::ModrinthError;

pub fn sha1_file(path: &Path) -> Result<String, ModrinthError> {
    let mut hasher = sha1::Sha1::new();
    stream(path, |chunk| hasher.update(chunk))?;
    Ok(hex(hasher.finalize().as_slice()))
}

#[cfg(feature = "instances")]
pub(crate) fn sha1_reader(from: impl std::io::Read) -> Result<String, ModrinthError> {
    let mut hasher = sha1::Sha1::new();
    read(from, |chunk| hasher.update(chunk))?;
    Ok(hex(hasher.finalize().as_slice()))
}

pub fn sha512_file(path: &Path) -> Result<String, ModrinthError> {
    let mut hasher = sha2::Sha512::new();
    stream(path, |chunk| hasher.update(chunk))?;
    Ok(hex(hasher.finalize().as_slice()))
}

pub fn sha1_bytes(bytes: &[u8]) -> String {
    let mut hasher = sha1::Sha1::new();
    hasher.update(bytes);
    hex(hasher.finalize().as_slice())
}

pub fn sha512_bytes(bytes: &[u8]) -> String {
    let mut hasher = sha2::Sha512::new();
    hasher.update(bytes);
    hex(hasher.finalize().as_slice())
}

pub fn verify_sha1(path: &Path, expected: &str) -> Result<(), ModrinthError> {
    let actual = sha1_file(path)?;
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(ModrinthError::HashMismatch {
            expected: expected.to_string(),
            actual,
        });
    }
    Ok(())
}

pub fn verify_sha512(path: &Path, expected: &str) -> Result<(), ModrinthError> {
    let actual = sha512_file(path)?;
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(ModrinthError::HashMismatch {
            expected: expected.to_string(),
            actual,
        });
    }
    Ok(())
}

pub(super) fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}
fn stream(path: &Path, update: impl FnMut(&[u8])) -> std::io::Result<()> {
    read(std::fs::File::open(path)?, update)
}

fn read(mut f: impl std::io::Read, mut update: impl FnMut(&[u8])) -> std::io::Result<()> {
    let mut buf = [0; 65536];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        update(&buf[..n]);
    }
}
