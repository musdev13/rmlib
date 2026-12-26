//! Settings that name a pack by its file, which an upgrade may rename.

use std::path::{Path, PathBuf};

use super::dto::UpgradeKind;
use super::error::UpgradeError;
use super::plan::DISABLED;

/// Old and new file names, without `.disabled`.
type Renames<'a> = [(&'a str, &'a str)];

/// What has to change along with the files, worked out before anything does.
pub(crate) struct References {
    /// Settings files and their new content.
    files: Vec<(PathBuf, Vec<u8>)>,
    /// `<pack>.txt` files, which hold the options of a shader.
    moves: Vec<(PathBuf, PathBuf)>,
}

fn settings_files(kind: UpgradeKind) -> &'static [&'static str] {
    match kind {
        UpgradeKind::Mods | UpgradeKind::Plugins => &[],
        UpgradeKind::ResourcePacks => &["options.txt"],
        // OptiFine, Iris and its port to NeoForge
        UpgradeKind::Shaders => &[
            "optionsshaders.txt",
            "config/iris.properties",
            "config/oculus.properties",
        ],
    }
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn renamed<'a>(name: &str, renames: &Renames<'a>) -> Option<&'a str> {
    let found = renames.iter().find(|(old, _)| *old == name);
    found.map(|(_, new)| *new)
}

/// Changes the lines for which `change` has an answer; their endings stay.
fn change_lines(bytes: &[u8], change: impl Fn(&[u8]) -> Option<Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        let text = line.strip_suffix(b"\n").unwrap_or(line);
        let text = text.strip_suffix(b"\r").unwrap_or(text);
        match change(text) {
            Some(new) => out.extend(new),
            None => out.extend(text),
        }
        out.extend(&line[text.len()..]);
    }
    out
}

/// `"file/Name.zip"`; before Minecraft 1.13 just `"Name.zip"`.
fn change_pack_id(token: &[u8], renames: &Renames<'_>) -> Option<Vec<u8>> {
    let id: String = serde_json::from_slice(token).ok()?;
    let name = id.strip_prefix("file/").unwrap_or(&id);
    let prefix = &id[..id.len() - name.len()];
    let new = renamed(name, renames)?;
    serde_json::to_vec(&format!("{prefix}{new}")).ok()
}

/// A line of `options.txt`: `resourcePacks:["vanilla","file/Name.zip"]`.
fn change_option(line: &[u8], renames: &Renames<'_>) -> Option<Vec<u8>> {
    let keys: [&[u8]; 2] = [b"resourcePacks:", b"incompatibleResourcePacks:"];
    if !keys.iter().any(|key| line.starts_with(key)) {
        return None;
    }
    let mut out = Vec::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.iter().position(|b| *b == b'"') {
        let mut escaped = false;
        let end = rest[start + 1..].iter().position(|b| {
            let closes = *b == b'"' && !escaped;
            escaped = *b == b'\\' && !escaped;
            closes
        })?;
        let (token, after) = rest[start..].split_at(end + 2);
        out.extend(&rest[..start]);
        match change_pack_id(token, renames) {
            Some(new) => out.extend(new),
            None => out.extend(token),
        }
        rest = after;
    }
    out.extend(rest);
    Some(out)
}

/// The value of a Java properties file.
fn unescape(value: &[u8]) -> Option<String> {
    let text = match std::str::from_utf8(value) {
        Ok(text) => text.to_string(),
        Err(_) => value.iter().map(|b| char::from(*b)).collect(),
    };
    let mut units = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        let c = match c {
            '\\' => match chars.next()? {
                'u' => {
                    let digits: String = chars.by_ref().take(4).collect();
                    units.push(u16::from_str_radix(&digits, 16).ok()?);
                    continue;
                }
                't' => '\t',
                'n' => '\n',
                'r' => '\r',
                'f' => '\u{c}',
                other => other,
            },
            other => other,
        };
        units.extend(c.encode_utf16(&mut [0; 2]).iter());
    }
    String::from_utf16(&units).ok()
}

fn escape(value: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        match c {
            '\\' | '=' | ':' | '#' | '!' => out.extend(['\\', c]),
            ' ' if out.is_empty() => out.push_str("\\ "),
            ' '..='~' => out.push(c),
            _ => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
        }
    }
    out
}

/// A line of a properties file: `shaderPack=Name.zip`.
fn change_property(line: &[u8], renames: &Renames<'_>) -> Option<Vec<u8>> {
    let rest = line.trim_ascii_start().strip_prefix(b"shaderPack")?;
    let rest = rest.trim_ascii_start();
    let value = rest.strip_prefix(b"=").or(rest.strip_prefix(b":"))?;
    let value = value.trim_ascii_start();
    let new = renamed(&unescape(value)?, renames)?;
    let mut out = line[..line.len() - value.len()].to_vec();
    out.extend(escape(new).bytes());
    Some(out)
}

impl References {
    /// Finds what names the packs that `files`, old and new names, rename in the folder `dir`.
    pub fn find<'a>(
        instance: &Path,
        dir: &Path,
        kind: UpgradeKind,
        files: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, UpgradeError> {
        let mut found = References {
            files: Vec::new(),
            moves: Vec::new(),
        };
        let mut renames = Vec::new();
        for (file, new_file) in files {
            let base = |name| str::strip_suffix(name, DISABLED).unwrap_or(name);
            let (old, new) = (base(file), base(new_file));
            // With an enabled file of the same name, that one is meant
            let shadowed = file != old && (exists(&dir.join(old)) || exists(&dir.join(new)));
            if old != new && !shadowed {
                renames.push((old, new));
            }
        }
        for name in settings_files(kind) {
            let path = instance.join(name);
            if !path.is_file() {
                continue;
            }
            let bytes = std::fs::read(&path).map_err(UpgradeError::io(&path))?;
            let changed = change_lines(&bytes, |line| match kind {
                UpgradeKind::ResourcePacks => change_option(line, &renames),
                _ => change_property(line, &renames),
            });
            if changed == bytes {
                continue;
            }
            // A snapshot could not restore what is outside
            let outside = |path: &Path| path != instance && path.is_symlink();
            if outside(&path) || path.parent().is_some_and(outside) {
                return Err(UpgradeError::LinkedModsDir(path));
            }
            found.files.push((path, changed));
        }
        if kind == UpgradeKind::Shaders {
            let options = |name: &str| dir.join(format!("{name}.txt"));
            let moves = renames
                .iter()
                .map(|(old, new)| (options(old), options(new)));
            found.moves = moves.filter(|(old, _)| exists(old)).collect();
        }
        Ok(found)
    }

    /// Does not move `paths`, which the change replaces itself.
    #[cfg(any(
        feature = "resman-mods",
        feature = "resman-resourcepacks",
        feature = "resman-shaders"
    ))]
    pub fn leave(&mut self, paths: &std::collections::HashSet<PathBuf>) {
        self.moves
            .retain(|(old, new)| !paths.contains(old) && !paths.contains(new));
    }

    /// Brings them in line with the new names. Existing shader options stay.
    pub fn update(mut self) -> Result<(), UpgradeError> {
        for (path, content) in &self.files {
            musutils::fs::write_atomic(path, content).map_err(UpgradeError::io(path))?;
        }
        // One may have to make room for another
        while let Some(free) = self.moves.iter().position(|(_, new)| !exists(new)) {
            let (old, new) = self.moves.remove(free);
            std::fs::rename(&old, &new).map_err(UpgradeError::io(&old))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RENAMES: &Renames<'_> = &[("A 1.zip", "A 2.zip"), ("Ä=1.zip", "Ü=2.zip")];

    fn text(bytes: Option<Vec<u8>>) -> Option<String> {
        bytes.map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn only_the_renamed_packs_of_a_list_change() {
        let change = |line: &str| text(change_option(line.as_bytes(), RENAMES));
        assert_eq!(
            change(r#"resourcePacks:["vanilla", "file/A 1.zip","file/x\"A 1.zip","file/\u00c4\u003d1.zip"]"#)
                .unwrap(),
            r#"resourcePacks:["vanilla", "file/A 2.zip","file/x\"A 1.zip","file/Ü=2.zip"]"#
        );
        assert_eq!(
            change(r#"incompatibleResourcePacks:["A 1.zip"]"#).unwrap(),
            r#"incompatibleResourcePacks:["A 2.zip"]"#
        );
        assert_eq!(change(r#"lastServer:"A 1.zip""#), None);
        assert_eq!(change(r#"resourcePacks:["file/A 1.zip"#), None);
        assert_eq!(
            change_lines(b"a\r\nresourcePacks:[\"A 1.zip\"]\r\n\xff", |line| {
                change_option(line, RENAMES)
            }),
            b"a\r\nresourcePacks:[\"A 2.zip\"]\r\n\xff"
        );
    }

    #[test]
    fn properties_are_read_and_written_with_escapes() {
        let change = |line: &str| text(change_property(line.as_bytes(), RENAMES));
        assert_eq!(change("shaderPack=A 1.zip").unwrap(), "shaderPack=A 2.zip");
        assert_eq!(
            change(" shaderPack : A\\ 1.zip").unwrap(),
            " shaderPack : A 2.zip"
        );
        assert_eq!(
            change("shaderPack=\\u00C4\\=1.zip").unwrap(),
            "shaderPack=\\u00DC\\=2.zip"
        );
        assert_eq!(change("shaderPackage=A 1.zip"), None);
        assert_eq!(change("shaderPack=B.zip"), None);
        assert_eq!(change("#shaderPack=A 1.zip"), None);
    }
}
