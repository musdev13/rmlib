use std::io::{Read, Seek};

#[cfg(any(feature = "resman-mods", feature = "resman-resourcepacks"))]
use serde_json::Value;

// A small archive can unpack into gigabytes
#[cfg(any(feature = "resman-mods", feature = "resman-resourcepacks"))]
const MAX_ENTRY_SIZE: u64 = 8 * 1024 * 1024;

#[cfg(any(feature = "resman-mods", feature = "resman-resourcepacks"))]
pub(crate) fn read_entry<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
) -> Option<Vec<u8>> {
    read_entry_up_to(zip, name, MAX_ENTRY_SIZE)
}

/// `None` also for one that is larger than `limit`.
pub(crate) fn read_entry_up_to<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
    limit: u64,
) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    zip.by_name(name)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut buf)
        .ok()?;
    (buf.len() as u64 <= limit).then_some(buf)
}

/// JSON of a mod or pack, also with a byte order mark or, as Fabric accepts it, with
/// line breaks inside of texts.
#[cfg(any(feature = "resman-mods", feature = "resman-resourcepacks"))]
pub(crate) fn parse_json(json: &[u8]) -> serde_json::Result<Value> {
    let json = json.strip_prefix(b"\xef\xbb\xbf").unwrap_or(json);
    serde_json::from_slice(json).or_else(|error| {
        let json = String::from_utf8_lossy(json).replace(|c: char| c < ' ', " ");
        serde_json::from_str(&json).map_err(|_| error)
    })
}

/// What `${file.jarVersion}` stands for.
#[cfg(feature = "resman-mods")]
pub(crate) fn jar_version<R: Read + Seek>(zip: &mut zip::ZipArchive<R>) -> Option<String> {
    let manifest = read_entry(zip, "META-INF/MANIFEST.MF")?;
    // A long line goes on after a line break and a space
    let manifest = String::from_utf8_lossy(&manifest)
        .replace("\r\n", "\n")
        .replace("\n ", "");
    let version = manifest
        .lines()
        .find_map(|line| line.strip_prefix("Implementation-Version:"))?
        .trim();
    (!version.is_empty() && !version.contains("${")).then(|| version.to_string())
}

#[cfg(all(test, any(feature = "resman-mods", feature = "resman-resourcepacks")))]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn archive(size: u64) -> zip::ZipArchive<Cursor<Vec<u8>>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("a", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&vec![0; size as usize]).unwrap();
        zip::ZipArchive::new(zip.finish().unwrap()).unwrap()
    }

    #[test]
    fn oversized_entry_is_not_read() {
        let read = |size| read_entry(&mut archive(size), "a").map(|b| b.len() as u64);
        assert_eq!(read(MAX_ENTRY_SIZE), Some(MAX_ENTRY_SIZE));
        assert_eq!(read(MAX_ENTRY_SIZE + 1), None);
    }
}
