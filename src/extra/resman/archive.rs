use std::io::{Read, Seek};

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
