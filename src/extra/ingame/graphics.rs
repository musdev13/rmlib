//! The one setting of the game the launcher may change for the menu.

use std::io::Read;
use std::path::Path;

const KEY: &[u8] = b"preferredGraphicsBackend";
const LINE: &str = "preferredGraphicsBackend:\"opengl\"";
/// Versions with the option are not obfuscated.
const OPTIONS_CLASS: &str = "net/minecraft/client/Options.class";

/// Writes the preference into `options.txt` of `game_dir` if the game of
/// `client_jar` has this option. Every other line is kept.
pub(crate) fn prefer_opengl(game_dir: &Path, client_jar: &Path) -> Result<(), String> {
    let Some(data_version) = has_option(client_jar)? else {
        return Ok(());
    };
    let path = game_dir.join("options.txt");
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    let old = match std::fs::read(&path) {
        Ok(old) => Some(old),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(failed(e)),
    };
    let new = with_opengl(old.as_deref(), data_version);
    if old.as_deref() == Some(&new[..]) {
        return Ok(());
    }
    std::fs::create_dir_all(game_dir).map_err(failed)?;
    // A link stays a link
    let target = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    musutils::fs::write_atomic(&target, new).map_err(failed)
}

/// `Some` if the game has the option, with its data version if the JAR tells it.
fn has_option(client_jar: &Path) -> Result<Option<Option<u64>>, String> {
    let failed = |e: String| format!("{}: {e}", client_jar.display());
    let file = std::fs::File::open(client_jar).map_err(|e| failed(e.to_string()))?;
    let mut jar = zip::ZipArchive::new(file).map_err(|e| failed(e.to_string()))?;
    let mut entry = |name: &str| {
        let mut bytes = Vec::new();
        let mut entry = jar.by_name(name).ok()?;
        entry.read_to_end(&mut bytes).ok()?;
        Some(bytes)
    };
    if !entry(OPTIONS_CLASS).is_some_and(|class| class.windows(KEY.len()).any(|part| part == KEY)) {
        return Ok(None);
    }
    Ok(Some(entry("version.json").and_then(|bytes| {
        serde_json::from_slice::<serde_json::Value>(&bytes)
            .ok()?
            .get("world_version")?
            .as_u64()
    })))
}

fn with_opengl(old: Option<&[u8]>, data_version: Option<u64>) -> Vec<u8> {
    let Some(old) = old else {
        // Without a version the game would take the file for a very old one
        let version = data_version.map_or(String::new(), |v| format!("version:{v}\n"));
        return format!("{version}{LINE}\n").into_bytes();
    };
    let ending: &[u8] = if old.windows(2).any(|pair| pair == b"\r\n") {
        b"\r\n"
    } else {
        b"\n"
    };
    let mut new = Vec::new();
    let mut found = false;
    for line in old.split_inclusive(|byte| *byte == b'\n') {
        if line
            .strip_prefix(KEY)
            .is_some_and(|rest| rest.starts_with(b":"))
        {
            let text = line.trim_ascii_end();
            new.extend_from_slice(LINE.as_bytes());
            new.extend_from_slice(&line[text.len()..]);
            found = true;
        } else {
            new.extend_from_slice(line);
        }
    }
    if !found {
        if !new.is_empty() && !new.ends_with(b"\n") {
            new.extend_from_slice(ending);
        }
        new.extend_from_slice(LINE.as_bytes());
        new.extend_from_slice(ending);
    }
    new
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn jar(path: &Path, options: &[u8]) {
        let mut jar = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, bytes) in [
            (OPTIONS_CLASS, options),
            ("version.json", br#"{"world_version":5141}"#),
        ] {
            jar.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            jar.write_all(bytes).unwrap();
        }
        jar.finish().unwrap();
    }

    #[test]
    fn other_lines_are_kept() {
        let changed = with_opengl(
            Some(b"fov:1\r\npreferredGraphicsBackend:\"default\"\r\nlang:x\r\n"),
            None,
        );
        assert_eq!(
            changed,
            b"fov:1\r\npreferredGraphicsBackend:\"opengl\"\r\nlang:x\r\n"
        );
        assert_eq!(
            with_opengl(Some(b"fov:1"), None),
            b"fov:1\npreferredGraphicsBackend:\"opengl\"\n"
        );
    }

    #[test]
    fn only_a_game_with_the_option_is_changed() {
        let dir = tempfile::tempdir().unwrap();
        let client = dir.path().join("client.jar");
        let game = dir.path().join("game");
        jar(&client, b"renderDistance");
        prefer_opengl(&game, &client).unwrap();
        assert!(!game.exists());
        jar(&client, b"..preferredGraphicsBackend..");
        prefer_opengl(&game, &client).unwrap();
        assert_eq!(
            std::fs::read_to_string(game.join("options.txt")).unwrap(),
            "version:5141\npreferredGraphicsBackend:\"opengl\"\n"
        );
    }
}
