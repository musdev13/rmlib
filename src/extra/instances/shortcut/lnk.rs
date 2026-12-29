//! Windows shortcuts, following the Shell Link Binary File Format (MS-SHLLINK).

use std::path::{Path, PathBuf};

use super::ShortcutError;

pub(super) use std::fs::read;

const HEADER: usize = 76;
/// The size of the header and the class of a link.
const START: [u8; 20] = [
    0x4c, 0, 0, 0, 1, 0x14, 2, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46,
];
const FLAGS: usize = 20;
const SHOW: usize = 60;

const HAS_ID_LIST: u32 = 1;
const HAS_LINK_INFO: u32 = 1 << 1;
/// The flag of the first string; those of the others follow.
const HAS_NAME: u32 = 1 << 2;
const IS_UNICODE: u32 = 1 << 7;
const HAS_VARIABLES: u32 = 1 << 9;
const PREFER_VARIABLES: u32 = 1 << 25;

const NAME: usize = 0;
const DIR: usize = 2;
const ARGUMENTS: usize = 3;

/// Windows does not open a link with a longer path.
const MAX_PATH: usize = 259;

struct Link {
    header: [u8; HEADER],
    /// What Windows adds before the strings when it saves a link itself.
    target: Vec<u8>,
    /// Name, relative path, directory, arguments and icon.
    strings: [Option<String>; 5],
    /// The blocks of extra data.
    extra: Vec<u8>,
}

impl Link {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let (header, after_header) = bytes.split_first_chunk::<HEADER>()?;
        let flags = number(header, FLAGS);
        if !header.starts_with(&START) || flags & IS_UNICODE == 0 {
            return None;
        }
        let mut rest = after_header;
        if flags & HAS_ID_LIST != 0 {
            let (size, list) = rest.split_first_chunk()?;
            rest = list.get(usize::from(u16::from_le_bytes(*size))..)?;
        }
        if flags & HAS_LINK_INFO != 0 {
            let size = u32::from_le_bytes(*rest.first_chunk()?);
            rest = rest.get(usize::try_from(size).ok()?..)?;
        }
        let target = after_header[..after_header.len() - rest.len()].to_vec();
        let mut strings = [const { None }; 5];
        for (at, string) in strings.iter_mut().enumerate() {
            if flags & (HAS_NAME << at) == 0 {
                continue;
            }
            let (count, text) = rest.split_first_chunk()?;
            let (text, after) =
                text.split_at_checked(2 * usize::from(u16::from_le_bytes(*count)))?;
            let (units, _) = text.as_chunks();
            let units: Vec<u16> = units.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
            *string = Some(String::from_utf16(&units).ok()?);
            rest = after;
        }
        Some(Self {
            header: *header,
            target,
            strings,
            extra: rest.to_vec(),
        })
    }

    fn bytes(mut self) -> Vec<u8> {
        let mut flags = number(&self.header, FLAGS);
        for (at, string) in self.strings.iter().enumerate() {
            flags &= !(HAS_NAME << at);
            flags |= u32::from(string.is_some()) * (HAS_NAME << at);
        }
        self.set(FLAGS, flags);
        let mut bytes = self.header.to_vec();
        bytes.extend(self.target);
        for string in self.strings.iter().flatten() {
            let units: Vec<u16> = string.encode_utf16().collect();
            bytes.extend((units.len() as u16).to_le_bytes());
            bytes.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        }
        bytes.extend(self.extra);
        bytes
    }

    fn set(&mut self, at: usize, number: u32) {
        self.header[at..at + 4].copy_from_slice(&number.to_le_bytes());
    }
}

fn number(header: &[u8; HEADER], at: usize) -> u32 {
    u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
}

#[cfg(windows)]
pub(super) fn menu_dir() -> Option<PathBuf> {
    use windows_sys::Win32::UI::Shell::FOLDERID_Programs;
    crate::extra::known_folder::known_folder(&FOLDERID_Programs)
}

#[cfg(windows)]
pub(super) fn desktop_dir() -> Option<PathBuf> {
    use windows_sys::Win32::UI::Shell::FOLDERID_Desktop;
    crate::extra::known_folder::known_folder(&FOLDERID_Desktop)
}

/// The name of the file is what the user sees. Names of instances are valid file names.
pub(super) fn file_name(name: &str) -> String {
    format!("{name}.lnk")
}

/// One argument, quoted if it must be. Names and paths have no quotes themselves.
fn quoted(argument: &str) -> String {
    if !argument.contains([' ', '\t']) {
        return argument.to_string();
    }
    // Only before a quote does a backslash escape
    let slashes = argument.len() - argument.trim_end_matches('\\').len();
    format!("\"{argument}{}\"", "\\".repeat(slashes))
}

fn command(name: &str) -> String {
    format!("run --instance-name {}", quoted(name))
}

fn comment(name: &str) -> String {
    format!("Play the Minecraft instance {name}")
}

/// Whether two names or paths are the same for Windows.
fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// What follows the name in the arguments of a link that starts the instance `name`.
fn after_name<'a>(arguments: &'a str, name: &str) -> Option<&'a str> {
    let command = command(name);
    let (start, rest) = arguments.split_at_checked(command.len())?;
    (same(start, &command) && (rest.is_empty() || rest.starts_with(' '))).then_some(rest)
}

/// Links take only backslashes.
fn plain(path: &str) -> String {
    path.replace('/', "\\")
}

fn fits(path: &str) -> bool {
    path.encode_utf16().count() <= MAX_PATH
}

/// Windows shows the icon of the launcher for a link that names none.
pub(super) fn icon_value(_icon: Option<&Path>) -> String {
    String::new()
}

/// The link `bytes` as it is: an icon in it was chosen by the player.
pub(super) fn with_icon(bytes: &[u8], _icon: &str) -> Vec<u8> {
    bytes.to_vec()
}

/// `root` is given when it is not the configured instances directory.
pub(super) fn entry(
    name: &str,
    dir: &str,
    launcher: &str,
    root: Option<&str>,
    _icon: Option<&Path>,
) -> Vec<u8> {
    let launcher = plain(launcher);
    let mut arguments = command(name);
    if let Some(root) = root {
        arguments.push_str(&format!(" --instances {}", quoted(&plain(root))));
    }

    // The path of the launcher twice: in ASCII and in Unicode
    let mut extra = Vec::from(0x314_u32.to_le_bytes());
    extra.extend(0xa000_0001_u32.to_le_bytes());
    extra.extend(
        launcher
            .chars()
            .map(|c| if c.is_ascii() { c as u8 } else { b'?' }),
    );
    extra.resize(8 + 260, 0);
    extra.extend(launcher.encode_utf16().flat_map(u16::to_le_bytes));
    extra.resize(0x314, 0);
    // The end of the extra data
    extra.extend([0; 4]);

    let mut link = Link {
        header: [0; HEADER],
        target: Vec::new(),
        strings: [
            Some(comment(name)),
            None,
            Some(plain(dir)),
            Some(arguments),
            None,
        ],
        extra,
    };
    link.header[..START.len()].copy_from_slice(&START);
    link.set(FLAGS, IS_UNICODE | HAS_VARIABLES | PREFER_VARIABLES);
    // The console of the launcher starts minimized
    link.set(SHOW, 7);
    link.bytes()
}

/// The text of `path` if a link can carry it.
pub(super) fn exec_path(path: &Path) -> Result<&str, ShortcutError> {
    path.to_str()
        .filter(|p| path.is_absolute() && fits(p) && !p.starts_with(r"\\?\"))
        .ok_or_else(|| ShortcutError::Launcher(path.to_path_buf()))
}

/// Whether the link at `path` was made for the instance `name` in `dir`. Without `dir`
/// the comment tells it from one that the player made.
pub(super) fn owns(path: &Path, name: &str, dir: Option<&str>) -> bool {
    // A symbolic link could point at any file
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return false;
    }
    let Some(link) = read(path).ok().and_then(|bytes| Link::parse(&bytes)) else {
        return false;
    };
    let has =
        |at: usize, wanted: &dyn Fn(&str) -> bool| link.strings[at].as_deref().is_some_and(wanted);
    has(ARGUMENTS, &|text| after_name(text, name).is_some())
        && match dir {
            Some(dir) => has(DIR, &|text| same(text, &plain(dir))),
            None => has(NAME, &|text| same(text, &comment(name))),
        }
}

/// The link `bytes` with the name and directory of `new` where it has those of `old`.
pub(super) fn renamed(
    bytes: &[u8],
    (old, _): (&str, &str),
    (new, new_dir): (&str, &str),
) -> Vec<u8> {
    let Some(mut link) = Link::parse(bytes) else {
        return bytes.to_vec();
    };
    if link.strings[NAME] == Some(comment(old)) {
        link.strings[NAME] = Some(comment(new));
    }
    let arguments = link.strings[ARGUMENTS].take().unwrap_or_default();
    link.strings[ARGUMENTS] = Some(match after_name(&arguments, old) {
        Some(rest) => format!("{}{rest}", command(new)),
        None => arguments,
    });
    link.strings[DIR] = Some(plain(new_dir));
    link.bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CJK: &str = "проба 日本";

    fn strings(bytes: &[u8]) -> [Option<String>; 5] {
        Link::parse(bytes).unwrap().strings
    }

    fn some(text: &str) -> Option<String> {
        Some(text.to_string())
    }

    #[test]
    fn a_link_is_read_back() {
        let bytes = entry(CJK, "C:/i/проба 日本", r"C:\r\ы.exe", None, None);
        let link = Link::parse(&bytes).unwrap();
        assert_eq!(number(&link.header, FLAGS), 0x0200_02b4);
        assert_eq!(number(&link.header, SHOW), 7);
        assert_eq!(
            link.strings,
            [
                some("Play the Minecraft instance проба 日本"),
                None,
                some(r"C:\i\проба 日本"),
                some("run --instance-name \"проба 日本\""),
                None,
            ]
        );
        assert_eq!(link.extra.len(), 0x314 + 4);
        assert!(link.extra[8..].starts_with(b"C:\\r\\?.exe\0"));
        let path: Vec<u8> = "C:\\r\\ы.exe\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(link.extra[268..].starts_with(&path));
        assert_eq!(link.bytes(), bytes);

        for damaged in [&bytes[..80], &bytes[1..], b"", b"[Desktop Entry]\n"] {
            assert!(Link::parse(damaged).is_none());
        }
    }

    #[test]
    fn arguments_are_quoted_for_windows() {
        assert_eq!(quoted("fun"), "fun");
        assert_eq!(quoted(r"D:\games\"), r"D:\games\");
        assert_eq!(quoted("my pack"), "\"my pack\"");
        assert_eq!(quoted(r"D:\my games\"), r#""D:\my games\\""#);
        let bytes = entry("my pack", r"C:\i", r"C:\rml.exe", Some("D:/my games"), None);
        assert_eq!(
            strings(&bytes)[ARGUMENTS],
            some(r#"run --instance-name "my pack" --instances "D:\my games""#)
        );
    }

    #[test]
    fn a_link_is_known_by_its_arguments() {
        let rest = |arguments, name| after_name(arguments, name);
        assert_eq!(rest("run --instance-name fun", "fun"), Some(""));
        assert_eq!(rest("run --instance-name FUN --ely", "fun"), Some(" --ely"));
        assert_eq!(rest("run --instance-name \"fun 2\"", "fun 2"), Some(""));
        for other in [
            "",
            "run",
            "run --instance-name",
            "fun",
            "run --instance-name funny",
        ] {
            assert_eq!(rest(other, "fun"), None, "{other:?}");
        }
        assert_eq!(rest("run --instance-name \"fun 2\"", "fun"), None);
        assert_eq!(rest("run --instance-name ы", "ab"), None);
    }

    #[test]
    fn a_link_that_the_player_made_is_not_ours() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fun.lnk");
        let bytes = entry("fun", r"C:\i", r"C:\rml.exe", None, None);
        std::fs::write(&path, &bytes).unwrap();
        assert!(owns(&path, "FUN", None) && owns(&path, "fun", Some(r"C:\i")));
        let mut link = Link::parse(&bytes).unwrap();
        link.strings[NAME] = some("mine");
        std::fs::write(&path, link.bytes()).unwrap();
        assert!(!owns(&path, "fun", None) && owns(&path, "fun", Some(r"C:\i")));
    }

    #[test]
    fn what_windows_added_to_a_link_is_kept() {
        let mut link = Link::parse(&entry("old", r"C:\old", r"C:\rml.exe", None, None)).unwrap();
        link.set(
            FLAGS,
            number(&link.header, FLAGS) | HAS_ID_LIST | HAS_LINK_INFO,
        );
        link.target = vec![3, 0, 1, 2, 3, 6, 0, 0, 0, 4, 5];
        link.strings[1] = some(r"..\rml.exe");
        link.strings[ARGUMENTS] = some("run --instance-name old --ely");
        link.strings[4] = some(r"C:\mine.ico");
        let (target, extra) = (link.target.clone(), link.extra.clone());

        let bytes = renamed(&link.bytes(), ("old", r"C:\old"), ("new 1", "C:/new 1"));
        let link = Link::parse(&bytes).unwrap();
        assert_eq!((link.target, link.extra), (target, extra));
        assert_eq!(
            link.strings,
            [
                some("Play the Minecraft instance new 1"),
                some(r"..\rml.exe"),
                some(r"C:\new 1"),
                some("run --instance-name \"new 1\" --ely"),
                some(r"C:\mine.ico"),
            ]
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_link_carries_only_ordinary_paths() {
        for good in [r"C:\rml.exe", r"\\server\share\rml.exe", "C:/a b/rml.exe"] {
            assert!(exec_path(Path::new(good)).is_ok(), "{good}");
        }
        let long = format!(r"C:\{}", "a".repeat(257));
        for bad in ["rml.exe", r"\rml.exe", r"\\?\C:\rml.exe", &long] {
            assert!(exec_path(Path::new(bad)).is_err(), "{bad}");
        }
        for dir in [menu_dir(), desktop_dir()].into_iter().flatten() {
            assert!(dir.is_absolute());
        }
    }
}
