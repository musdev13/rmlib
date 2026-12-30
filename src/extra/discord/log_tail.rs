use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Enough to tell the log of one run from that of another: it begins with the time.
const HEAD: usize = 64;
const PIECE: u64 = 1024 * 1024;

/// Follows `logs/latest.log`, which Minecraft has since 1.7.
#[derive(Debug)]
pub struct LogTail {
    path: PathBuf,
    head: Vec<u8>,
    at: u64,
}

impl LogTail {
    /// What the log holds by now belongs to an earlier run and is not read.
    pub fn new(dir: &Path) -> Self {
        let mut tail = Self {
            path: dir.join("logs").join("latest.log"),
            head: Vec::new(),
            at: 0,
        };
        if let Some((mut file, length)) = tail.open() {
            tail.head = head(&mut file, HEAD).unwrap_or_default();
            tail.at = length;
        }
        tail
    }

    /// The whole lines written since the last call.
    pub fn read(&mut self) -> Vec<String> {
        self.next_piece().unwrap_or_default()
    }

    fn open(&self) -> Option<(File, u64)> {
        // A pipe or a device could be waited for
        let metadata = std::fs::metadata(&self.path).ok()?;
        if !metadata.is_file() {
            return None;
        }
        Some((File::open(&self.path).ok()?, metadata.len()))
    }

    fn next_piece(&mut self) -> Option<Vec<String>> {
        let (mut file, length) = self.open()?;
        let head = head(&mut file, HEAD)?;
        // The game moves the old log away and begins another
        if length < self.at || !head.starts_with(&self.head) {
            self.at = 0;
        }
        self.head = head;
        file.seek(SeekFrom::Start(self.at)).ok()?;
        let mut piece = Vec::new();
        file.take(PIECE).read_to_end(&mut piece).ok()?;
        let whole = match piece.iter().rposition(|&byte| byte == b'\n') {
            Some(end) => end + 1,
            // One endless line is passed over
            None if piece.len() as u64 == PIECE => piece.len(),
            None => return None,
        };
        self.at += whole as u64;
        let text = String::from_utf8_lossy(&piece[..whole]);
        Some(text.lines().map(str::to_string).collect())
    }
}

fn head(file: &mut File, length: usize) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut head = Vec::new();
    file.take(length as u64).read_to_end(&mut head).ok()?;
    Some(head)
}
