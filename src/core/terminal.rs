//! Printing text from files, servers and the game so that it cannot control the terminal.

use std::borrow::Cow;
use std::fmt::Display;
use std::io::{ErrorKind, Read, Write};

/// How much of an escape sequence without its end is waited for.
const MAX_SEQUENCE: usize = 4096;

/// One line without escape sequences, control or text direction characters;
/// tabs become spaces.
pub(crate) fn sanitize(text: &str) -> String {
    clean(text, false).0
}

/// [`sanitize`], and how much of the text it took: with `more` to come, a sequence
/// without its end is left.
fn clean(text: &str, more: bool) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut column = 0;
    let mut endless = false;
    while let Some(c) = rest.chars().next() {
        let mut len = c.len_utf8();
        match c {
            '\u{1b}' | '\u{9b}' => match sequence(rest) {
                Some(end) => len = end,
                None if more => break,
                None => len = rest.len(),
            },
            // Also a letter in a wrong encoding: then no end follows, and the text stays
            '\u{90}' | '\u{98}' | '\u{9d}'..='\u{9f}' if !endless => match sequence(rest) {
                Some(end) => len = end,
                None => endless = true,
            },
            '\t' => {
                let spaces = 4 - column % 4;
                out.extend(std::iter::repeat_n(' ', spaces));
                column += spaces;
            }
            c if c.is_control() => {}
            '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}' => {}
            c => {
                out.push(c);
                column += 1;
            }
        }
        rest = &rest[len..];
    }
    (out, text.len() - rest.len())
}

/// Removes the `§x` colour codes of the game's messages.
#[cfg(any(feature = "instances", feature = "resman-resourcepacks"))]
pub(crate) fn without_colours(text: &str) -> Cow<'_, str> {
    if !text.contains('§') {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out.into()
}

/// [`sanitize`] for errors, paths and other things that print themselves.
pub(crate) fn printable(value: impl Display) -> String {
    sanitize(&value.to_string())
}

/// Prints what a process writes until it closes the stream. An unfinished line is
/// printed at once, for it can be a question. If `to` is closed the reading goes on,
/// else the process would wait on a full pipe.
pub(crate) fn print_output(mut from: impl Read, mut to: impl Write) {
    let mut bytes = vec![0; 16 * 1024];
    let mut len = 0;
    let mut text = String::new();
    loop {
        let read = match from.read(&mut bytes[len..]) {
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            read => read.unwrap_or(0),
        };
        len += read;
        let line = bytes[..len].iter().rposition(|b| *b == b'\n');
        let line = line.map_or(0, |end| end + 1);
        let end = match std::str::from_utf8(&bytes[line..len]) {
            // The rest of the letter has not been read yet
            Err(e) if read > 0 && e.error_len().is_none() => line + e.valid_up_to(),
            _ => len,
        };
        let mut out = String::new();
        for part in bytes[..end].split_inclusive(|b| *b == b'\n') {
            text.push_str(&decode(part));
            let ended = part.ends_with(b"\n");
            let (cleaned, used) = clean(&text, !ended && text.len() < MAX_SEQUENCE);
            out.push_str(&cleaned);
            if ended {
                out.push('\n');
            }
            text.drain(..used);
        }
        let _ = to.write_all(out.as_bytes()).and_then(|()| to.flush());
        // What is left in `text` is a sequence that never ended
        if read == 0 {
            break;
        }
        bytes.copy_within(end..len, 0);
        len -= end;
    }
}

/// Text from a pipe. On Windows it can be in the code page of the system: Java writes in
/// it when its output is not a console.
pub(crate) fn decode(bytes: &[u8]) -> Cow<'_, str> {
    #[cfg(windows)]
    if std::str::from_utf8(bytes).is_err()
        && let Ok(len) = i32::try_from(bytes.len())
    {
        use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
        // No code page gives more than one unit for a byte
        let mut wide = vec![0; bytes.len()];
        // SAFETY: both buffers have `len` elements
        let written =
            unsafe { MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), len) };
        return String::from_utf16_lossy(&wide[..written as usize]).into();
    }
    String::from_utf8_lossy(bytes)
}

/// Length of the escape sequence `text` starts with, `None` without its end.
fn sequence(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().map(|(at, c)| (c, at + c.len_utf8()));
    let (mut kind, _) = chars.next()?;
    if kind == '\u{1b}' {
        let (second, end) = chars.next()?;
        kind = match second {
            '[' => '\u{9b}',
            // OSC and the other sequences that carry a string, ended by BEL or ST
            ']' | 'P' | 'X' | '^' | '_' => '\u{9d}',
            ' '..='/' => second,
            _ => return Some(end),
        };
    }
    let mut escaped = false;
    let last = chars.find(|(c, _)| match kind {
        '\u{9b}' => matches!(c, '@'..='~'),
        ' '..='/' => !matches!(c, ' '..='/'),
        _ => {
            let ends = matches!(c, '\u{7}' | '\u{9c}') || (escaped && *c == '\\');
            escaped = *c == '\u{1b}';
            ends
        }
    });
    last.map(|(_, end)| end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_that_controls_the_terminal_is_left() {
        for (text, clean) in [
            ("\u{1b}[31mred\u{1b}[0m \u{1b}[2J\u{9b}5Aup", "red up"),
            (
                "\u{1b}]0;title\u{7}a\u{1b}]8;;url\u{1b}\\b\u{9d}2;c\u{9c}",
                "ab",
            ),
            ("\u{1b}(Bx\u{1b}7y\u{1b}", "xy"),
            ("a\rb\u{8}c\u{0}\nd", "abcd"),
            ("\u{202e}evil\u{2066}\u{feff}\u{200f}", "evil"),
            ("a\tb", "a   b"),
            ("Привет, 世界", "Привет, 世界"),
            // Without an end
            ("a\u{1b}]b", "a"),
            ("a\u{1b}[1;2", "a"),
            // A letter in a wrong encoding, not a sequence
            ("Ð\u{9f}Ñ\u{80}Ð¸Ð²ÐµÑ\u{82}", "ÐÑÐ¸Ð²ÐµÑ"),
        ] {
            assert_eq!(sanitize(text), clean, "{text:?}");
        }
        assert_eq!(printable(format_args!("{}\u{7}", 5)), "5");
    }

    #[test]
    fn a_line_of_unfinished_sequences_takes_no_time() {
        let started = std::time::Instant::now();
        assert_eq!(sanitize(&"\u{9d}".repeat(300_000)), "");
        assert!(started.elapsed().as_secs() < 10);
    }

    #[cfg(windows)]
    #[test]
    fn letters_in_the_code_page_of_the_system() {
        // SAFETY: only asks for a number
        let letter = match unsafe { windows_sys::Win32::Globalization::GetACP() } {
            1251 => 'й',
            1252 => 'é',
            _ => return,
        };
        assert_eq!(decode(b"caf\xe9"), format!("caf{letter}"));
        assert_eq!(decode("Привет é".as_bytes()), "Привет é");
    }

    /// Gives a few bytes at a time.
    struct Parts<'a>(&'a [u8], usize);

    impl Read for Parts<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let len = self.1.min(buffer.len());
            self.0.read(&mut buffer[..len])
        }
    }

    #[test]
    fn output_can_come_in_parts() {
        let text = "\u{1b}[31mПривет\u{1b}[0m\r\n\n\u{1b}]0;title\u{7}世界\nlast\u{1b}";
        for size in 1..text.len() + 1 {
            let mut out = Vec::new();
            print_output(Parts(text.as_bytes(), size), &mut out);
            assert_eq!(String::from_utf8(out).unwrap(), "Привет\n\n世界\nlast");
        }
    }

    #[test]
    fn a_line_without_an_end_is_not_kept() {
        struct Longest(usize, usize);
        impl Write for Longest {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                *self = Longest(self.0.max(bytes.len()), self.1 + bytes.len());
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut out = Longest(0, 0);
        let text = std::io::repeat(b'x').take(1 << 22);
        print_output(text.chain(&b"\x1b]never ends"[..]), &mut out);
        assert!(out.0 < 1 << 16, "{}", out.0);
        assert_eq!(out.1, 1 << 22);
        // Waits for the end of a sequence, but not for ever
        let mut out = Longest(0, 0);
        print_output(
            (&b"\x1b]"[..]).chain(std::io::repeat(b'x').take(1 << 20)),
            &mut out,
        );
        assert!(out.1 > 1 << 19, "{}", out.1);
    }

    #[test]
    fn a_closed_terminal_does_not_stop_the_reading() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Err(ErrorKind::BrokenPipe.into())
            }
        }
        let output = "line\n".repeat(100_000);
        let mut left = output.as_bytes();
        print_output(&mut left, Closed);
        assert!(left.is_empty());
    }
}
