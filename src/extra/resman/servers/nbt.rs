//! Just enough of uncompressed NBT to change a file and keep the rest as it was.
//!
//! Strings stay the modified UTF-8 bytes of the file, and values that are never
//! looked at stay raw, so writing what was read gives the same bytes.

/// Vanilla allows as much.
const MAX_DEPTH: usize = 512;
/// Tags in one file, to bound what a hostile one can make us allocate.
const MAX_TAGS: usize = 1 << 20;

pub(super) const END: u8 = 0;
pub(super) const BYTE: u8 = 1;
const BYTE_ARRAY: u8 = 7;
pub(super) const STRING: u8 = 8;
pub(super) const LIST: u8 = 9;
pub(super) const COMPOUND: u8 = 10;
const INT_ARRAY: u8 = 11;
const LONG_ARRAY: u8 = 12;

pub(super) type Entries = Vec<(Vec<u8>, Tag)>;

pub(super) enum Tag {
    /// A number or an array, with its length, as in the file.
    Raw(u8, Vec<u8>),
    String(Vec<u8>),
    /// The type of the elements, which an empty list has too.
    List(u8, Vec<Tag>),
    Compound(Entries),
}

impl Tag {
    fn id(&self) -> u8 {
        match self {
            Tag::Raw(id, _) => *id,
            Tag::String(_) => STRING,
            Tag::List(..) => LIST,
            Tag::Compound(_) => COMPOUND,
        }
    }
}

struct Reader<'a> {
    rest: &'a [u8],
    tags: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], &'static str> {
        let (taken, rest) = self.rest.split_at_checked(len).ok_or("cut short")?;
        self.rest = rest;
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8, &'static str> {
        Ok(self.take(1)?[0])
    }

    fn string(&mut self) -> Result<Vec<u8>, &'static str> {
        let len = self.take(2)?;
        let len = u16::from_be_bytes([len[0], len[1]]);
        Ok(self.take(len.into())?.to_vec())
    }

    fn count(&mut self) -> Result<usize, &'static str> {
        let count = self.take(4)?;
        let count = i32::from_be_bytes([count[0], count[1], count[2], count[3]]);
        usize::try_from(count).map_err(|_| "negative length")
    }

    fn payload(&mut self, id: u8, depth: usize) -> Result<Tag, &'static str> {
        self.tags += 1;
        if self.tags > MAX_TAGS {
            return Err("too many tags");
        }
        if depth > MAX_DEPTH {
            return Err("nested too deeply");
        }
        Ok(match id {
            BYTE..=6 => {
                let size = [1, 2, 4, 8, 4, 8][usize::from(id - 1)];
                Tag::Raw(id, self.take(size)?.to_vec())
            }
            BYTE_ARRAY | INT_ARRAY | LONG_ARRAY => {
                let start = self.rest;
                let size = match id {
                    BYTE_ARRAY => 1,
                    INT_ARRAY => 4,
                    _ => 8,
                };
                let len = self.count()?.checked_mul(size).ok_or("too long")?;
                self.take(len)?;
                Tag::Raw(id, start[..4 + len].to_vec())
            }
            STRING => Tag::String(self.string()?),
            LIST => {
                let of = self.byte()?;
                let count = self.count()?;
                if of == END && count > 0 {
                    return Err("a list of nothing with elements");
                }
                // Not allocated ahead: the count is only a claim
                let mut items = Vec::new();
                for _ in 0..count {
                    items.push(self.payload(of, depth + 1)?);
                }
                Tag::List(of, items)
            }
            COMPOUND => {
                let mut entries = Vec::new();
                loop {
                    let id = self.byte()?;
                    if id == END {
                        break;
                    }
                    let name = self.string()?;
                    entries.push((name, self.payload(id, depth + 1)?));
                }
                Tag::Compound(entries)
            }
            _ => return Err("unknown tag type"),
        })
    }
}

/// The name and the entries of the root compound.
pub(super) fn read(bytes: &[u8]) -> Result<(Vec<u8>, Entries), &'static str> {
    let mut reader = Reader {
        rest: bytes,
        tags: 0,
    };
    if reader.byte()? != COMPOUND {
        return Err("not uncompressed NBT");
    }
    let name = reader.string()?;
    let Tag::Compound(entries) = reader.payload(COMPOUND, 0)? else {
        return Err("not a compound");
    };
    if !reader.rest.is_empty() {
        return Err("data after the end");
    }
    Ok((name, entries))
}

fn string(out: &mut Vec<u8>, text: &[u8]) {
    // Read with this length or checked before it was added
    out.extend((text.len() as u16).to_be_bytes());
    out.extend(text);
}

fn compound(out: &mut Vec<u8>, entries: &Entries) {
    for (name, tag) in entries {
        out.push(tag.id());
        string(out, name);
        payload(out, tag);
    }
    out.push(END);
}

fn payload(out: &mut Vec<u8>, tag: &Tag) {
    match tag {
        Tag::Raw(_, bytes) => out.extend(bytes),
        Tag::String(text) => string(out, text),
        Tag::List(of, items) => {
            out.push(*of);
            out.extend((items.len() as i32).to_be_bytes());
            for item in items {
                payload(out, item);
            }
        }
        Tag::Compound(entries) => compound(out, entries),
    }
}

pub(super) fn write(name: &[u8], entries: &Entries) -> Vec<u8> {
    let mut out = vec![COMPOUND];
    string(&mut out, name);
    compound(&mut out, entries);
    out
}

/// Java's modified UTF-8: NUL is two bytes, and characters beyond the BMP are
/// two surrogates of three bytes each.
pub(super) fn encode(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for unit in text.encode_utf16() {
        match unit {
            1..=0x7f => out.push(unit as u8),
            0 | 0x80..=0x7ff => out.extend([0xc0 | (unit >> 6) as u8, 0x80 | (unit & 0x3f) as u8]),
            _ => out.extend([
                0xe0 | (unit >> 12) as u8,
                0x80 | ((unit >> 6) & 0x3f) as u8,
                0x80 | (unit & 0x3f) as u8,
            ]),
        }
    }
    out
}

/// For showing and comparing; bytes that are not valid become U+FFFD.
pub(super) fn decode(bytes: &[u8]) -> String {
    let mut units = Vec::new();
    let mut rest = bytes;
    while let Some((&first, tail)) = rest.split_first() {
        let (len, start) = match first {
            0..=0x7f => (0, u16::from(first)),
            0xc0..=0xdf => (1, u16::from(first & 0x1f)),
            0xe0..=0xef => (2, u16::from(first & 0x0f)),
            _ => (0, 0xfffd),
        };
        match tail.get(..len) {
            Some(more) if more.iter().all(|b| b & 0xc0 == 0x80) => {
                units.push(
                    more.iter()
                        .fold(start, |unit, b| (unit << 6) | u16::from(b & 0x3f)),
                );
                rest = &tail[len..];
            }
            _ => {
                units.push(0xfffd);
                rest = tail;
            }
        }
    }
    String::from_utf16_lossy(&units)
}
