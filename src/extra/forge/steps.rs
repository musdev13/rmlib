//! Runs the steps of an installer in a temporary directory with the layout of the official one.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::profile::{Archive, Profile, Step, extract, maven_path};
use crate::core::disk::check_space;
use crate::core::version::install::sha1_file;
use crate::core::version::{ErrorType, with_path};
use crate::extra::installer::{InstallerOutput, run_and_collect};

const GAME: &str = "minecraft.jar";
const LIBRARIES: &str = "libraries";

pub(super) struct Work<'a> {
    pub dir: &'a Path,
    pub installer: &'a str,
    pub version_id: &'a str,
    pub game_jar: &'a Path,
    pub libs: &'a Path,
    pub java: &'a Path,
    pub check_hashes: bool,
    pub output: InstallerOutput,
}

fn failed(what: String) -> ErrorType {
    ErrorType::Installer(what)
}

fn artifact(text: &str) -> Option<&str> {
    text.strip_prefix('[')?.strip_suffix(']')
}

/// `{KEY}` stands for a value of `data`, `'text'` for itself, and `\` escapes a character.
fn replace_tokens(text: &str, data: &BTreeMap<String, String>) -> Result<String, ErrorType> {
    let invalid = || failed(format!("the installer has an invalid argument: {text}"));
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        let end = match c {
            '\\' => {
                out.push(chars.next().ok_or_else(invalid)?);
                continue;
            }
            '{' => '}',
            '\'' => '\'',
            c => {
                out.push(c);
                continue;
            }
        };
        let mut inner = String::new();
        loop {
            match chars.next().ok_or_else(invalid)? {
                '\\' => inner.push(chars.next().ok_or_else(invalid)?),
                c if c == end => break,
                c => inner.push(c),
            }
        }
        match end {
            '}' => out.push_str(data.get(&inner).ok_or_else(invalid)?),
            _ => out.push_str(&inner),
        }
    }
    Ok(out)
}

fn main_class(jar: &Path) -> Result<String, ErrorType> {
    let mut archive = super::profile::open(jar)?;
    let manifest = super::profile::read_text(&mut archive, "META-INF/MANIFEST.MF")?;
    // A long line goes on in the next one, after a space
    let manifest = manifest.replace("\r\n", "\n").replace("\n ", "");
    let class = manifest
        .lines()
        .find_map(|line| line.strip_prefix("Main-Class:"));
    let class = class.map(str::trim).filter(|class| !class.is_empty());
    class
        .map(str::to_string)
        .ok_or_else(|| failed(format!("{} has no main class", jar.display())))
}

impl Work<'_> {
    fn path(&self, library: &str) -> PathBuf {
        self.dir.join(LIBRARIES).join(library)
    }

    /// Paths are relative: Java 8 loses letters outside of the encoding of Windows.
    fn data(
        &self,
        profile: &Profile,
        archive: &mut Archive,
    ) -> Result<BTreeMap<String, String>, ErrorType> {
        let mut data = BTreeMap::new();
        for (key, value) in &profile.data {
            let value = if let Some(name) = artifact(value) {
                format!("{LIBRARIES}/{}", maven_path(name)?)
            } else if let Some(text) = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
                text.to_string()
            } else {
                let entry = value.trim_start_matches('/');
                if !crate::core::safe_relative(entry) {
                    return Err(failed(format!("the installer has an unsafe path: {value}")));
                }
                let file = format!("files/{entry}");
                extract(archive, entry, &self.dir.join(&file), None)?;
                file
            };
            data.insert(key.clone(), value);
        }
        for (key, value) in [
            ("SIDE", "client"),
            ("MINECRAFT_JAR", GAME),
            ("MINECRAFT_VERSION", self.version_id),
            ("ROOT", "."),
            ("INSTALLER", self.installer),
            ("LIBRARY_DIR", LIBRARIES),
        ] {
            data.insert(key.to_string(), value.to_string());
        }
        Ok(data)
    }

    /// Libraries that are not there yet are made by a step.
    fn copy_tools(&self, steps: &[Step]) -> Result<HashSet<String>, ErrorType> {
        let mut copied = HashSet::new();
        for step in steps {
            let programs = std::iter::once(&step.jar).chain(&step.classpath);
            let files = step.args.iter().filter_map(|arg| artifact(arg));
            for name in programs.map(String::as_str).chain(files) {
                let path = maven_path(name)?;
                let from = self.libs.join(&path);
                if from.is_file() && copied.insert(path.clone()) {
                    let to = self.path(&path);
                    let dir = to.parent().unwrap_or(self.dir);
                    std::fs::create_dir_all(dir).map_err(with_path(dir))?;
                    std::fs::copy(&from, &to).map_err(with_path(&from))?;
                }
            }
        }
        Ok(copied)
    }

    fn command(&self, step: &Step, data: &BTreeMap<String, String>) -> Result<Command, ErrorType> {
        let mut classpath = Vec::new();
        for name in std::iter::once(&step.jar).chain(&step.classpath) {
            classpath.push(format!("{LIBRARIES}/{}", maven_path(name)?));
        }
        let main = main_class(&self.path(&maven_path(&step.jar)?))?;
        let mut command = Command::new(self.java);
        command
            .current_dir(self.dir)
            .arg("-cp")
            .arg(classpath.join(if cfg!(windows) { ";" } else { ":" }))
            .arg(main);
        for arg in &step.args {
            command.arg(match artifact(arg) {
                Some(name) => format!("{LIBRARIES}/{}", maven_path(name)?),
                None => replace_tokens(arg, data)?,
            });
        }
        Ok(command)
    }

    /// Returns the files that were made, as paths in the libraries, with the SHA-1 if known.
    pub(super) async fn run(
        &self,
        profile: &Profile,
        archive: &mut Archive,
    ) -> Result<BTreeMap<String, Option<String>>, ErrorType> {
        let size = std::fs::metadata(self.game_jar).map_err(with_path(self.game_jar))?;
        // The client in several forms, and its mappings
        check_space(self.dir, size.len().saturating_mul(6)).map_err(with_path(self.dir))?;
        std::fs::copy(self.game_jar, self.dir.join(GAME)).map_err(with_path(self.game_jar))?;
        let data = self.data(profile, archive)?;
        let copied = self.copy_tools(&profile.steps)?;

        let mut hashes = BTreeMap::new();
        for (at, step) in profile.steps.iter().enumerate() {
            let what = format!("step {} of {}, {},", at + 1, profile.steps.len(), step.jar);
            run_and_collect(self.command(step, &data)?, self.output, &what).await?;
            for (file, sha1) in &step.outputs {
                let file = match artifact(file) {
                    Some(name) => format!("{LIBRARIES}/{}", maven_path(name)?),
                    None => replace_tokens(file, &data)?,
                };
                let sha1 = replace_tokens(sha1, &data)?;
                let path = self.dir.join(&file);
                if !path.is_file() {
                    return Err(failed(format!("{what} did not make {file}")));
                }
                if self.check_hashes && !sha1_file(&path)?.eq_ignore_ascii_case(&sha1) {
                    return Err(failed(format!("{what} made a damaged {file}")));
                }
                if let Some(library) = file.strip_prefix("libraries/")
                    && self.check_hashes
                {
                    hashes.insert(library.to_string(), sha1);
                }
            }
        }

        let mut made = BTreeMap::new();
        let root = self.dir.join(LIBRARIES);
        list(&root, "", &mut |file| {
            if !copied.contains(&file) {
                let sha1 = hashes.get(&file).cloned();
                made.insert(file, sha1);
            }
        })
        .map_err(with_path(&root))?;
        Ok(made)
    }

    pub(super) fn keep(&self, file: &str) -> Result<(), ErrorType> {
        let to = self.libs.join(file);
        let dir = to.parent().unwrap_or(self.libs);
        std::fs::create_dir_all(dir).map_err(with_path(dir))?;
        // The libraries may be on another disk than the versions
        let mut temp = crate::core::download::temp_file(dir, false).map_err(with_path(dir))?;
        let from = self.path(file);
        let mut made = std::fs::File::open(&from).map_err(with_path(&from))?;
        std::io::copy(&mut made, temp.as_file_mut()).map_err(with_path(&to))?;
        super::profile::place(temp.into_temp_path(), &to)
    }
}

fn list(dir: &Path, prefix: &str, found: &mut impl FnMut(String)) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            list(&entry.path(), &format!("{name}/"), found)?;
        } else if kind.is_file() {
            found(name);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_as_in_the_installer_of_forge() {
        let data = BTreeMap::from([("KEY".to_string(), "a b".to_string())]);
        let replace = |text: &str| replace_tokens(text, &data);
        for (text, expected) in [
            ("--input", "--input"),
            ("{KEY}", "a b"),
            ("x{KEY}y{KEY}", "xa bya b"),
            ("'{KEY}'", "{KEY}"),
            ("'a'", "a"),
            (r"\{KEY\}", "{KEY}"),
            (r"'it\'s'", "it's"),
            ("", ""),
        ] {
            assert_eq!(replace(text).unwrap(), expected, "{text}");
        }
        for text in ["{KEY", "'a", "{OTHER}", r"a\"] {
            assert!(replace(text).is_err(), "{text}");
        }
    }
}
