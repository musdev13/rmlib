//! The output of a server: the last lines in memory, and a log file of limited size.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub(super) const LOG: &str = "logs/rml-console.log";
const OLD_LOG: &str = "logs/rml-console.1.log";
/// The log starts anew at this size; the one before is kept.
const LOG_SIZE: u64 = 5 * 1024 * 1024;
const KEPT_LINES: usize = 2000;
/// About how much one answer to a client may hold.
const ANSWER_SIZE: usize = 256 * 1024;

pub(super) struct Console {
    lines: VecDeque<String>,
    /// The number of the last line; the first one is 1.
    last: u64,
    path: PathBuf,
    old: PathBuf,
    log: Option<File>,
    written: u64,
    limit: u64,
}

pub(super) struct Lines {
    pub lines: Vec<String>,
    pub next: u64,
    /// How many were asked for but are no longer kept.
    pub skipped: u64,
}

impl Console {
    pub fn open(server: &Path) -> io::Result<Self> {
        let mut console = Self {
            lines: VecDeque::new(),
            last: 0,
            path: server.join(LOG),
            old: server.join(OLD_LOG),
            log: None,
            written: 0,
            limit: LOG_SIZE,
        };
        if let Some(parent) = console.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        console.rotate()?;
        Ok(console)
    }

    fn rotate(&mut self) -> io::Result<()> {
        // Windows does not rename an open file
        self.log = None;
        match std::fs::rename(&self.path, &self.old) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        self.log = Some(File::create(&self.path)?);
        self.written = 0;
        Ok(())
    }

    /// A log that cannot be written does not stop the server.
    pub fn push(&mut self, line: String) {
        if self.written >= self.limit {
            let _ = self.rotate();
        }
        if let Some(log) = &mut self.log {
            let entry = format!("{line}\n");
            self.written += entry.len() as u64;
            let _ = log.write_all(entry.as_bytes());
        }
        self.last += 1;
        self.lines.push_back(line);
        if self.lines.len() > KEPT_LINES {
            self.lines.pop_front();
        }
    }

    pub fn last(&self) -> u64 {
        self.last
    }

    /// The lines after number `after`, as many as fit in one answer. A number from
    /// another run gives everything that is kept.
    pub fn after(&self, after: u64) -> Lines {
        let after = if after > self.last { 0 } else { after };
        let gone = self.last - self.lines.len() as u64;
        let start = after.max(gone);
        let mut size = 0;
        let lines: Vec<String> = self
            .lines
            .iter()
            .skip((start - gone) as usize)
            .take_while(|line| {
                let fits = size < ANSWER_SIZE;
                size += line.len();
                fits
            })
            .cloned()
            .collect();
        Lines {
            next: start + lines.len() as u64,
            skipped: start - after,
            lines,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursors_and_sizes() {
        let temp = tempfile::tempdir().unwrap();
        let mut console = Console::open(temp.path()).unwrap();
        console.limit = 5000;
        assert_eq!(console.after(0).next, 0);
        for n in 1..=(KEPT_LINES + 10) {
            console.push(format!("line {n}"));
        }
        let all = console.after(0);
        assert_eq!((all.lines.len(), all.skipped), (KEPT_LINES, 10));
        assert_eq!(all.lines[0], "line 11");
        assert_eq!(all.next, KEPT_LINES as u64 + 10);
        assert!(console.after(all.next).lines.is_empty());
        assert_eq!(console.after(all.next - 1).lines, ["line 2010"]);
        assert_eq!(console.after(99_999).lines.len(), KEPT_LINES);

        for name in [LOG, OLD_LOG] {
            let size = std::fs::metadata(temp.path().join(name)).unwrap().len();
            assert!(size > 0 && size < 5100, "{size}");
        }

        let long = "x".repeat(ANSWER_SIZE);
        for _ in 0..3 {
            console.push(long.clone());
        }
        let last = console.last();
        let part = console.after(last - 3);
        assert_eq!((part.lines.len(), part.next), (1, last - 2));
    }
}
