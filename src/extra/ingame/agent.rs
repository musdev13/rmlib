use std::path::{Path, PathBuf};

use super::settings::{DEFAULT_HOTKEY, parse_hotkey};

/// Built from `ingame/` by `ingame/build.sh`.
const JAR: &[u8] = include_bytes!("../../../ingame/prebuilt/rml-ingame.jar");
const JAR_NAME: &str = "rml-ingame.jar";
/// The agent is Java 8 bytecode; an older Java would not start the game with it.
const OLDEST_JAVA: u32 = 8;

/// The `-javaagent` argument for a game run by `java`, after the JAR was put into
/// `libs`, and what to warn of. `Err` says why the menu has to be left out.
pub(crate) fn argument(
    java: &str,
    spawn_dir: &Path,
    libs: &Path,
    hotkey: Option<&str>,
) -> Result<(String, Option<String>), String> {
    match java_major(java, spawn_dir) {
        Some(major) if major >= OLDEST_JAVA => {}
        Some(major) => {
            return Err(format!(
                "it needs Java {OLDEST_JAVA}, the game runs on {major}"
            ));
        }
        None => return Err(format!("the version of {java:?} cannot be told")),
    }
    let name = hotkey.unwrap_or(DEFAULT_HOTKEY);
    let parsed = parse_hotkey(name);
    let warning = parsed
        .is_none()
        .then(|| format!("unknown menu hotkey {name:?}, using {DEFAULT_HOTKEY}"));
    let hotkey = parsed.unwrap_or(DEFAULT_HOTKEY);
    // The game is started in another directory
    let jar = std::path::absolute(libs.join(JAR_NAME)).map_err(|e| e.to_string())?;
    let path = jar
        .to_str()
        .filter(|path| !path.contains('='))
        .ok_or_else(|| format!("Java cannot take an agent from {}", jar.display()))?;
    install(&jar).map_err(|e| format!("{}: {e}", jar.display()))?;
    Ok((format!("-javaagent:{path}=hotkey={hotkey}"), warning))
}

/// Writes the JAR unless it is there already.
fn install(jar: &Path) -> std::io::Result<()> {
    if std::fs::read(jar).is_ok_and(|found| found == JAR) {
        return Ok(());
    }
    if let Some(dir) = jar.parent() {
        std::fs::create_dir_all(dir)?;
    }
    musutils::fs::write_atomic(jar, JAR)
}

/// From the `release` file beside the Java, else by asking it.
fn java_major(java: &str, spawn_dir: &Path) -> Option<u32> {
    let program = find_program(java, spawn_dir)?;
    let release = std::fs::canonicalize(&program)
        .ok()
        .and_then(|real| Some(real.parent()?.parent()?.join("release")))
        .and_then(|path| std::fs::read_to_string(path).ok());
    if let Some(major) = release.as_deref().and_then(release_major) {
        return Some(major);
    }
    let mut command = std::process::Command::new(program);
    command.arg("-version").current_dir(spawn_dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().ok()?;
    let text = String::from_utf8_lossy(&output.stderr);
    major_of(text.split_once("version \"")?.1)
}

fn find_program(java: &str, spawn_dir: &Path) -> Option<PathBuf> {
    let path = Path::new(java);
    if path.components().count() > 1 {
        return Some(spawn_dir.join(path));
    }
    let name = if cfg!(windows) && path.extension().is_none() {
        format!("{java}.exe")
    } else {
        java.to_string()
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(&name))
        .find(|path| path.is_file())
}

fn release_major(release: &str) -> Option<u32> {
    let version = release
        .lines()
        .find_map(|line| line.strip_prefix("JAVA_VERSION="))?;
    major_of(version.trim().trim_matches('"'))
}

/// `1.8.0_402` is 8, `17.0.2` is 17.
fn major_of(version: &str) -> Option<u32> {
    let mut numbers = version
        .split(|c: char| !c.is_ascii_digit())
        .map(|part| part.parse::<u32>().ok());
    match numbers.next()?? {
        1 => numbers.next()?,
        major => Some(major),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory laid out as a Java with this `release` file.
    fn java(version: &str) -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("bin")).unwrap();
        let java = dir.path().join("bin").join("java");
        std::fs::write(&java, "").unwrap();
        let release = format!("JAVA_VERSION=\"{version}\"\n");
        std::fs::write(dir.path().join("release"), release).unwrap();
        let java = java.to_str().unwrap().to_string();
        (dir, java)
    }

    #[test]
    fn java_before_8_gets_no_agent() {
        let (dir, java) = java("1.7.0_80");
        let libs = dir.path().join("libs");
        assert!(argument(&java, dir.path(), &libs, None).is_err());
        assert!(!libs.exists());
    }

    #[test]
    fn the_jar_is_written_and_repaired() {
        let (dir, java) = java("1.8.0_402");
        let libs = dir.path().join("libs");
        let jar = libs.join(JAR_NAME);
        let argument = |key| argument(&java, dir.path(), &libs, key).unwrap().0;
        let expected = |key: &str| format!("-javaagent:{}=hotkey={key}", jar.display());
        assert_eq!(argument(None), expected("rshift"));
        std::fs::write(&jar, "broken").unwrap();
        assert_eq!(argument(Some("F8")), expected("f8"));
        assert_eq!(std::fs::read(&jar).unwrap(), JAR);
        assert_eq!(argument(Some("banana")), expected("rshift"));
    }

    #[test]
    fn versions_of_java() {
        assert_eq!(major_of("1.8.0_402"), Some(8));
        assert_eq!(major_of("17.0.2"), Some(17));
        assert_eq!(major_of("21"), Some(21));
    }
}
