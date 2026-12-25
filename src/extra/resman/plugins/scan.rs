use std::io;
use std::path::{Path, PathBuf};

use super::dto::PluginInfo;
use super::parse::{Document, parse};
use super::toggle::is_enabled;
use crate::extra::resman::archive::read_entry_up_to;

// Real ones are a few kilobytes
const MAX_SIZE: u64 = 1024 * 1024;

/// Where the plugins of the server in `server` are.
pub fn plugins_dir(server: &Path) -> PathBuf {
    server.join("plugins")
}

/// Copies the `.jar` at `source` into `dir`, the plugins of a server.
/// An existing file, enabled or not, is not replaced.
pub fn add(source: &Path, dir: &Path) -> io::Result<PathBuf> {
    crate::extra::resman::add::add_file(source, dir, "jar")
}

fn is_jar(name: &str) -> bool {
    let base = name.strip_suffix(".disabled").unwrap_or(name);
    base.ends_with(".jar")
}

/// The jars of a directory, sorted by file name; none if it is not there.
pub fn scan_dir(dir: &Path) -> io::Result<Vec<PluginInfo>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut found = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let jar = path
            .file_name()
            .is_some_and(|n| is_jar(&n.to_string_lossy()));
        if jar && path.is_file() {
            found.push(info_from_file(&path)?);
        }
    }
    found.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(found)
}

fn read_description(path: &Path) -> Option<Document> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
    let bytes = ["plugin.yml", "paper-plugin.yml"]
        .into_iter()
        .find_map(|name| read_entry_up_to(&mut zip, name, MAX_SIZE))?;
    Some(parse(&String::from_utf8_lossy(&bytes)))
}

/// Of one jar. One that cannot be read is told by its file name.
pub fn info_from_file(path: &Path) -> io::Result<PluginInfo> {
    if !path.metadata()?.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file"));
    }
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    let base = file.strip_suffix(".disabled").unwrap_or(&file);
    let mut info = PluginInfo {
        path: path.to_path_buf(),
        enabled: is_enabled(path),
        name: base.strip_suffix(".jar").unwrap_or(base).to_string(),
        file: file.into_owned(),
        ..Default::default()
    };
    let Some(mut yml) = read_description(path) else {
        return Ok(info);
    };
    if let Some(name) = yml.text("name") {
        info.name = name;
    }
    info.version = yml.text("version");
    info.description = yml.text("description");
    info.website = yml.text("website");
    info.api_version = yml.text("api-version");
    info.folia_supported = yml
        .text("folia-supported")
        .is_some_and(|v| v.eq_ignore_ascii_case("true"));
    info.authors = yml.list("author");
    for author in yml.list("authors") {
        if !info.authors.contains(&author) {
            info.authors.push(author);
        }
    }
    info.depend = yml.list("depend");
    info.depend.append(&mut yml.required);
    info.soft_depend = yml.list("softdepend");
    info.soft_depend.append(&mut yml.optional);
    Ok(info)
}
