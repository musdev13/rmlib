//! The hash CurseForge knows files by: MurmurHash2 with the seed 1, of the bytes that are
//! not a tab, line break or space.

#[cfg(all(feature = "modrinth", feature = "instances"))]
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;

use super::client::{CurseForge, GAME};
use super::dto::{Data, FingerprintMatch, Matches};
use super::error::CurseForgeError;

const SEED: u32 = 1;
const M: u32 = 0x5bd1_e995;
const BATCH: usize = 1000;

fn counts(byte: u8) -> bool {
    !matches!(byte, 9 | 10 | 13 | 32)
}

struct Murmur {
    hash: u32,
    block: [u8; 4],
    filled: usize,
}

impl Murmur {
    /// `length` is that of all bytes to come.
    fn new(length: u32) -> Self {
        Self {
            hash: SEED ^ length,
            block: [0; 4],
            filled: 0,
        }
    }

    fn push(&mut self, byte: u8) {
        self.block[self.filled] = byte;
        self.filled += 1;
        if self.filled == 4 {
            let mut k = u32::from_le_bytes(self.block).wrapping_mul(M);
            k = (k ^ (k >> 24)).wrapping_mul(M);
            self.hash = self.hash.wrapping_mul(M) ^ k;
            (self.block, self.filled) = ([0; 4], 0);
        }
    }

    fn finish(mut self) -> u32 {
        if self.filled > 0 {
            self.hash = (self.hash ^ u32::from_le_bytes(self.block)).wrapping_mul(M);
        }
        let hash = (self.hash ^ (self.hash >> 13)).wrapping_mul(M);
        hash ^ (hash >> 15)
    }
}

pub fn fingerprint(bytes: &[u8]) -> u32 {
    let bytes = || bytes.iter().copied().filter(|byte| counts(*byte));
    let mut murmur = Murmur::new(bytes().count() as u32);
    bytes().for_each(|byte| murmur.push(byte));
    murmur.finish()
}

fn each(path: &Path, mut take: impl FnMut(u8)) -> std::io::Result<()> {
    let mut file = BufReader::with_capacity(65536, std::fs::File::open(path)?);
    loop {
        let chunk = file.fill_buf()?;
        if chunk.is_empty() {
            return Ok(());
        }
        let length = chunk.len();
        chunk.iter().filter(|b| counts(**b)).for_each(|b| take(*b));
        file.consume(length);
    }
}

/// Reads the file twice: the length comes first.
pub fn fingerprint_file(path: &Path) -> std::io::Result<u32> {
    let mut length = 0u32;
    each(path, |_| length = length.wrapping_add(1))?;
    let mut murmur = Murmur::new(length);
    each(path, |byte| murmur.push(byte))?;
    Ok(murmur.finish())
}

impl CurseForge {
    /// The files that CurseForge knows among those with these fingerprints.
    pub async fn files_by_fingerprints(
        &self,
        fingerprints: &[u32],
    ) -> Result<Vec<FingerprintMatch>, CurseForgeError> {
        let mut found = Vec::new();
        for batch in fingerprints.chunks(BATCH) {
            let body = serde_json::json!({ "fingerprints": batch });
            let path = format!("/v1/fingerprints/{GAME}");
            let answer: Data<Matches> = self.post(&path, &body).await?;
            found.extend(answer.data.exact_matches);
        }
        Ok(found)
    }
}

#[cfg(all(feature = "modrinth", feature = "instances"))]
pub(crate) struct Print {
    fingerprint: u32,
    pub sha1: String,
}

#[cfg(all(feature = "modrinth", feature = "instances"))]
impl Print {
    pub fn new(fingerprint: u32, sha1: &str) -> Self {
        Self {
            fingerprint,
            sha1: sha1.to_ascii_lowercase(),
        }
    }

    pub fn of(path: &Path, sha1: &str) -> std::io::Result<Self> {
        Ok(Self::new(fingerprint_file(path)?, sha1))
    }
}

#[cfg(all(feature = "modrinth", feature = "instances"))]
impl CurseForge {
    /// By SHA-1: among millions of files another one can have the same fingerprint.
    pub(crate) async fn identify(
        &self,
        files: &[Print],
    ) -> Result<HashMap<String, FingerprintMatch>, CurseForgeError> {
        if files.is_empty() {
            return Ok(HashMap::new());
        }
        let prints: Vec<u32> = files.iter().map(|file| file.fingerprint).collect();
        let found = self.files_by_fingerprints(&prints).await?;
        let known = |file: &Print| {
            let mut found = found.iter();
            let same = found.find(|found| found.file.sha1().as_ref() == Some(&file.sha1))?;
            Some((file.sha1.clone(), same.clone()))
        };
        Ok(files.iter().filter_map(known).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_fingerprints() {
        for (text, wanted) in [
            // From the tests of the package `@meza/curseforge-fingerprint`
            ("# This is the first test file\n", 3608199863),
            ("# This is the second test file\n", 3493718775),
            // Computed with an implementation in another language
            ("", 1540447798),
            ("a", 626045324),
            ("ab", 1692487918),
            ("abc", 1621425345),
            ("abcd", 3376380438),
            ("a b\tc\r\nd", 3376380438),
            ("hello world", 2824650221),
        ] {
            assert_eq!(fingerprint(text.as_bytes()), wanted, "{text:?}");
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(fingerprint(&all), 2094645347);
    }

    #[test]
    fn a_file_has_the_fingerprint_of_its_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jar");
        for length in [0, 1, 65535, 65536, 65537, 200_003] {
            let bytes: Vec<u8> = (0..length).map(|i| (i * 31 % 251) as u8).collect();
            std::fs::write(&path, &bytes).unwrap();
            assert_eq!(fingerprint_file(&path).unwrap(), fingerprint(&bytes));
        }
        assert!(fingerprint_file(&dir.path().join("none")).is_err());
    }
}
