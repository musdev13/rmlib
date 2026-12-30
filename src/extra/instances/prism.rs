//! Making an instance out of a Prism Launcher or MultiMC one.
//!
//! The source, a directory or an exported zip, is only read. Commands it would run
//! are never taken over; they are reported as [`Skipped`].

use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;
use zip::ZipArchive;

use super::clean::size_of;
use super::error::InstanceError;
use super::name::sanitize_name;
use super::preview::{ImportPreview, PreviewFile};
use super::settings::{LaunchSettings, write_settings};
use super::store::{Instance, Instances, name_forge, one_loader, write_config};
use crate::core::disk::{check_copy, check_space};
use crate::core::run::{Resolution, split_args};
use crate::extra::profiles::{DEFAULT_INSTANCE_FILE, InstanceConfig};

const SETTINGS: &str = "instance.cfg";
const COMPONENTS: &str = "mmc-pack.json";
const GAME_DIRS: [&str; 2] = [".minecraft", "minecraft"];
const MAX_METADATA: u64 = 4 * 1024 * 1024;
const MAX_TOTAL: u64 = 64 * 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 250_000;
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct PrismImport {
    pub instance: Instance,
    /// Copied files.
    pub files: usize,
    pub skipped: Vec<Skipped>,
}

/// Something of the source that was not taken over.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Skipped {
    /// A command run around the game: the pre-launch, wrapper or exit command.
    Command { key: String, value: String },
    /// A JVM argument that runs a command or loads code from this machine.
    JvmArgument(String),
    /// The Java of the source is a path on its machine.
    JavaPath(String),
    /// Environment variables, which can make the game load other code.
    Environment(String),
    /// A link that leads outside the source or cannot be followed, or a special file.
    Link(PathBuf),
    /// An entry of the archive with an absolute path.
    AbsolutePath(String),
    /// `instance.cfg` is damaged: what it did not say has the default.
    Settings {
        /// The file, inside the archive if the source is one.
        file: PathBuf,
        reason: String,
    },
    /// The `rml.json` of the source, which could name any Java and command.
    OwnSettings,
    /// A file of a modpack that is not for the client.
    ServerOnly(String),
    /// A file of a modpack that CurseForge does not have any more.
    Gone { project: u32, file: u32 },
    /// A file of a modpack that has no place in an instance, such as a world.
    UnknownKind(String),
    /// Another file of the modpack has its name.
    SameName(String),
    /// A file of a modpack that cannot be checked: CurseForge gives no SHA-1 of it.
    NoHash(String),
}

impl fmt::Display for Skipped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Skipped::Command { key, value } => write!(f, "command {key}: {value:?}"),
            Skipped::JvmArgument(value) => write!(f, "JVM argument {value:?}"),
            Skipped::JavaPath(value) => write!(f, "Java path {value:?}"),
            Skipped::Environment(value) => write!(f, "environment variables: {value:?}"),
            Skipped::Link(path) => write!(f, "link or special file {}", path.display()),
            Skipped::AbsolutePath(name) => write!(f, "file with an absolute path {name:?}"),
            Skipped::Settings { file, reason } => write!(
                f,
                "settings of {}, which is damaged ({reason}); defaults are used instead",
                file.display()
            ),
            Skipped::OwnSettings => f.write_str("the rml.json of the source"),
            Skipped::ServerOnly(path) => write!(f, "server-only file {path:?}"),
            Skipped::Gone { project, file } => {
                write!(
                    f,
                    "file {file} of project {project}, not on CurseForge any more"
                )
            }
            Skipped::UnknownKind(name) => write!(f, "{name:?}, which is neither a mod nor a pack"),
            Skipped::SameName(name) => {
                write!(f, "{name:?}, another file of the modpack has its name")
            }
            Skipped::NoHash(name) => write!(f, "{name:?}, which has no SHA-1 to check it"),
        }
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub enum PrismError {
    Instance(InstanceError),
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Zip(zip::result::ZipError),
    /// Not a Prism Launcher or MultiMC instance, or one that cannot be read.
    Invalid(String),
    /// A loader or a customised component that rml cannot install.
    Unsupported(String),
    /// Paths that lead out of the instance, or more data than is accepted.
    Unsafe(String),
}

impl fmt::Display for PrismError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PrismError::Instance(e) => write!(f, "{e}"),
            PrismError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            PrismError::Zip(e) => write!(f, "cannot read the archive: {e}"),
            PrismError::Invalid(reason) => write!(f, "not a usable instance: {reason}"),
            PrismError::Unsupported(what) => write!(f, "unsupported: {what}"),
            PrismError::Unsafe(reason) => write!(f, "refused: {reason}"),
        }
    }
}

impl std::error::Error for PrismError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            PrismError::Instance(e) => Some(e),
            PrismError::Io { source, .. } => Some(source),
            PrismError::Zip(e) => Some(e),
            _ => None,
        }
    }
}

impl From<InstanceError> for PrismError {
    fn from(e: InstanceError) -> Self {
        PrismError::Instance(e)
    }
}

impl From<zip::result::ZipError> for PrismError {
    fn from(e: zip::result::ZipError) -> Self {
        PrismError::Zip(e)
    }
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> PrismError {
    let path = path.to_path_buf();
    move |source| PrismError::Io { path, source }
}

fn too_large() -> PrismError {
    PrismError::Unsafe("the instance is larger than 64 GiB or has too many files".into())
}

/// What may still be copied.
struct Budget {
    bytes: u64,
    entries: usize,
}

impl Budget {
    fn new() -> Self {
        Self {
            bytes: MAX_TOTAL,
            entries: MAX_ENTRIES,
        }
    }

    fn take(&mut self, bytes: u64) -> Result<(), PrismError> {
        self.bytes = self.bytes.checked_sub(bytes).ok_or_else(too_large)?;
        self.entries = self.entries.checked_sub(1).ok_or_else(too_large)?;
        Ok(())
    }
}

/// `key=value` lines, as written by MultiMC and by Qt for Prism Launcher.
fn parse_settings(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut general = true;
    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}').trim();
        if let Some(section) = line.strip_prefix('[') {
            general = section.trim_end_matches(']') == "General";
        } else if general && let Some((key, value)) = line.split_once('=') {
            out.insert(key.trim().to_string(), unescape(value.trim()));
        }
    }
    out
}

/// What shows that `instance.cfg` is not read as it was meant.
fn damage(text: &str) -> Option<String> {
    let mut settings = false;
    for (number, line) in text.lines().enumerate() {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            continue;
        }
        if line.starts_with('[') || line.contains('\0') || !line.contains('=') {
            return Some(format!("line {} is not a setting", number + 1));
        }
        settings = true;
    }
    (!settings).then(|| "it has no settings".to_string())
}

fn unescape(value: &str) -> String {
    let value = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value);
    let mut out = String::new();
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('x') => {
                let mut code = 0u32;
                while let Some(digit) = chars.peek().and_then(|c| c.to_digit(16)) {
                    code = code.saturating_mul(16).saturating_add(digit);
                    chars.next();
                }
                out.extend(char::from_u32(code));
            }
            Some(c @ ('\\' | '"' | '\'' | '#' | ';' | '=')) => out.push(c),
            Some(other) => out.extend(['\\', other]),
            None => out.push('\\'),
        }
    }
    out
}

/// Versions of the game and the loader from `mmc-pack.json`. `patched` are the
/// component ids that the source replaces with files in `patches`.
fn components(text: &str, patched: &[String]) -> Result<InstanceConfig, PrismError> {
    let pack: Value = serde_json::from_str(text)
        .map_err(|e| PrismError::Invalid(format!("{COMPONENTS}: {e}")))?;
    let list = pack["components"]
        .as_array()
        .ok_or_else(|| PrismError::Invalid(format!("{COMPONENTS} has no components")))?;
    let mut config = InstanceConfig::default();
    for component in list {
        if component["disabled"].as_bool() == Some(true) {
            continue;
        }
        let uid = component["uid"]
            .as_str()
            .ok_or_else(|| PrismError::Invalid("a component has no uid".into()))?;
        if patched.iter().any(|p| p == uid) {
            return Err(PrismError::Unsupported(format!(
                "the component {uid} is customised (patches/{uid}.json)"
            )));
        }
        let slot = match uid {
            // Libraries that come with the game and the loaders
            "org.lwjgl" | "org.lwjgl3" | "net.fabricmc.intermediary" | "org.quiltmc.hashed" => {
                continue;
            }
            "net.minecraft" => &mut config.version_id,
            "net.fabricmc.fabric-loader" if cfg!(feature = "fabric") => &mut config.fabric,
            "org.quiltmc.quilt-loader" if cfg!(feature = "quilt") => &mut config.quilt,
            "net.neoforged" if cfg!(feature = "neoforge") => &mut config.neoforge,
            "net.minecraftforge" if cfg!(feature = "forge") => &mut config.forge,
            other => {
                return Err(PrismError::Unsupported(format!("the component {other}")));
            }
        };
        let version = component["version"]
            .as_str()
            .or_else(|| component["cachedVersion"].as_str())
            .filter(|v| crate::core::safe_name(v) && *v != ".." && *v != "latest")
            .ok_or_else(|| PrismError::Invalid(format!("no usable version of {uid}")))?;
        *slot = Some(version.to_string());
    }
    let Some(minecraft) = &config.version_id else {
        return Err(PrismError::Invalid("no Minecraft version".into()));
    };
    if one_loader(&config).is_err() {
        return Err(PrismError::Unsupported("two mod loaders".into()));
    }
    if minecraft == "1.20.1"
        && let Some(loader) = &mut config.neoforge
        && loader.starts_with("47.")
    {
        *loader = format!("1.20.1-{loader}");
    }
    if let Some(loader) = &mut config.forge {
        name_forge(minecraft, loader);
    }
    Ok(config)
}

fn runs_code(argument: &str) -> bool {
    argument.starts_with('@')
        || [
            "-javaagent:",
            "-agentlib:",
            "-agentpath:",
            "-XX:OnError",
            "-XX:OnOutOfMemoryError",
            "-XX:Flags=",
            "-XX:VMOptionsFile=",
        ]
        .iter()
        .any(|prefix| argument.starts_with(prefix))
}

/// An argument written so that `split_args` reads it back.
fn requote(argument: &str) -> String {
    if !argument.is_empty()
        && !argument.contains(|c: char| c.is_whitespace() || c == '"' || c == '\'')
    {
        return argument.to_string();
    }
    // Backslashes are doubled only where they would escape a quote
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in argument.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        if c == '"' {
            out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
        } else {
            out.extend(std::iter::repeat_n('\\', slashes));
        }
        slashes = 0;
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

/// Fills the settings of `instance.cfg` that have a counterpart here.
fn apply_settings(
    settings: &HashMap<String, String>,
    config: &mut InstanceConfig,
    launch: &mut LaunchSettings,
    skipped: &mut Vec<Skipped>,
) {
    let value = |key: &str| {
        settings
            .get(key)
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
    };
    let on = |key: &str| value(key) == Some("true");
    if on("OverrideMemory")
        && let Some(mib) = value("MaxMemAlloc").and_then(|v| v.parse::<u32>().ok())
        && mib > 0
    {
        config.ram = Some(format!("{mib}M"));
    }
    if on("OverrideJavaArgs")
        && let Some(args) = value("JvmArgs")
    {
        match split_args(args) {
            Ok(args) => {
                let (bad, good): (Vec<_>, Vec<_>) = args.into_iter().partition(|a| runs_code(a));
                skipped.extend(bad.into_iter().map(Skipped::JvmArgument));
                if !good.is_empty() {
                    let good: Vec<_> = good.iter().map(|a| requote(a)).collect();
                    config.jvm_args = Some(good.join(" "));
                }
            }
            Err(_) => skipped.push(Skipped::JvmArgument(args.to_string())),
        }
    }
    if on("OverrideWindow") && !on("LaunchMaximized") {
        let size = |key: &str| {
            value(key)
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|n| *n > 0)
        };
        launch.window = size("MinecraftWinWidth")
            .zip(size("MinecraftWinHeight"))
            .map(|(width, height)| Resolution { width, height });
    }
    if on("OverrideCommands") {
        for key in ["PreLaunchCommand", "WrapperCommand", "PostExitCommand"] {
            if let Some(command) = value(key) {
                skipped.push(Skipped::Command {
                    key: key.to_string(),
                    value: command.to_string(),
                });
            }
        }
    }
    if on("OverrideJavaLocation")
        && let Some(path) = value("JavaPath")
    {
        skipped.push(Skipped::JavaPath(path.to_string()));
    }
    if on("OverrideEnv")
        && let Some(env) = value("Env").filter(|v| *v != "{}" && *v != "@Invalid()")
    {
        skipped.push(Skipped::Environment(env.to_string()));
    }
}

struct Metadata {
    settings: String,
    /// Where `settings` comes from.
    settings_file: PathBuf,
    components: String,
    patched: Vec<String>,
}

struct Plan {
    name: Option<String>,
    config: InstanceConfig,
    launch: LaunchSettings,
    skipped: Vec<Skipped>,
}

fn plan(metadata: &Metadata) -> Result<Plan, PrismError> {
    let mut config = components(&metadata.components, &metadata.patched)?;
    let settings = parse_settings(&metadata.settings);
    let mut launch = LaunchSettings::default();
    let mut skipped = Vec::new();
    if let Some(reason) = damage(&metadata.settings) {
        skipped.push(Skipped::Settings {
            file: metadata.settings_file.clone(),
            reason,
        });
    }
    apply_settings(&settings, &mut config, &mut launch, &mut skipped);
    Ok(Plan {
        name: settings
            .get("name")
            .filter(|n| !n.trim().is_empty())
            .cloned(),
        config,
        launch,
        skipped,
    })
}

fn read_limited(reader: impl Read, path: &Path) -> Result<String, PrismError> {
    let mut text = String::new();
    reader
        .take(MAX_METADATA + 1)
        .read_to_string(&mut text)
        .map_err(io(path))?;
    if text.len() as u64 > MAX_METADATA {
        return Err(PrismError::Unsafe(format!(
            "{} is too large",
            path.display()
        )));
    }
    Ok(text)
}

/// A source directory.
struct Directory {
    root: PathBuf,
    game: Option<PathBuf>,
}

impl Directory {
    fn open(source: &Path) -> Result<(Self, Metadata), PrismError> {
        let read = |name: &str| {
            let path = source.join(name);
            // Never a pipe: opening one would block
            if !path.is_file() {
                return Err(PrismError::Invalid(format!(
                    "no {name} in {}",
                    source.display()
                )));
            }
            read_limited(File::open(&path).map_err(io(&path))?, &path)
        };
        let mut patched = Vec::new();
        if let Ok(entries) = std::fs::read_dir(source.join("patches")) {
            for entry in entries {
                let path = entry.map_err(io(source))?.path();
                if path.extension().is_some_and(|e| e == "json")
                    && let Some(uid) = path.file_stem().and_then(|s| s.to_str())
                {
                    patched.push(uid.to_string());
                }
            }
        }
        let metadata = Metadata {
            settings: read(SETTINGS)?,
            settings_file: source.join(SETTINGS),
            components: read(COMPONENTS)?,
            patched,
        };
        let root = source.canonicalize().map_err(io(source))?;
        let game = GAME_DIRS
            .iter()
            .map(|name| source.join(name))
            .find(|path| path.is_dir());
        Ok((Self { root, game }, metadata))
    }

    /// Copies the game directory into `to`, or only lists what would be copied.
    /// A link is followed only to a place inside it.
    fn copy(
        &self,
        to: Option<&Path>,
        skipped: &mut Vec<Skipped>,
    ) -> Result<Vec<PreviewFile>, PrismError> {
        let mut files = Vec::new();
        let Some(game) = &self.game else {
            return Ok(files);
        };
        let game = game.canonicalize().map_err(io(game))?;
        // Else a prepared source could have any directory copied
        if !game.starts_with(&self.root) || game == self.root {
            return Err(PrismError::Unsafe(
                "the game directory is a link that leads out of the instance".into(),
            ));
        }
        if let Some(to) = to {
            check_copy(&game, to, size_of(&game)).map_err(io(to))?;
        }
        let mut walk = Walk {
            game: &game,
            ancestors: vec![game.clone()],
            budget: Budget::new(),
            files: &mut files,
            skipped,
        };
        walk.directory(&game, to, Path::new(""))?;
        Ok(files)
    }
}

struct Walk<'a> {
    game: &'a Path,
    ancestors: Vec<PathBuf>,
    budget: Budget,
    files: &'a mut Vec<PreviewFile>,
    skipped: &'a mut Vec<Skipped>,
}

impl Walk<'_> {
    fn directory(
        &mut self,
        from: &Path,
        to: Option<&Path>,
        inside: &Path,
    ) -> Result<(), PrismError> {
        for entry in std::fs::read_dir(from).map_err(io(from))? {
            let entry = entry.map_err(io(from))?;
            let mut path = entry.path();
            let copy = to.map(|to| to.join(entry.file_name()));
            let inside = inside.join(entry.file_name());
            let mut kind = entry.file_type().map_err(io(&path))?;
            if kind.is_symlink() {
                let target = path.canonicalize().ok().filter(|t| {
                    t.starts_with(self.game)
                        && !self.ancestors.iter().any(|a| a.starts_with(t.as_path()))
                });
                let Some(target) = target else {
                    self.skipped.push(Skipped::Link(path));
                    continue;
                };
                kind = target.metadata().map_err(io(&target))?.file_type();
                path = target;
            }
            if kind.is_dir() {
                if self.ancestors.len() >= MAX_DEPTH {
                    return Err(too_large());
                }
                self.budget.take(0)?;
                if let Some(copy) = &copy {
                    std::fs::create_dir(copy).map_err(io(copy))?;
                }
                self.ancestors.push(path.clone());
                self.directory(&path, copy.as_deref(), &inside)?;
                self.ancestors.pop();
            } else if kind.is_file() {
                let size = path.metadata().map_err(io(&path))?.len();
                self.budget.take(size)?;
                if let Some(copy) = &copy {
                    std::fs::copy(&path, copy).map_err(io(&path))?;
                }
                self.files.push(copied(&inside, size));
            } else {
                self.skipped.push(Skipped::Link(path));
            }
        }
        Ok(())
    }
}

fn copied(path: &Path, size: u64) -> PreviewFile {
    PreviewFile {
        path: path
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
        size: Some(size),
        download: false,
        optional: false,
    }
}

/// An exported zip.
struct Archive {
    zip: ZipArchive<File>,
    /// Entries of the game directory: index and path inside it.
    game: Vec<(usize, PathBuf)>,
    size: u64,
    /// Names of entries that are left out for their absolute paths.
    absolute: Vec<String>,
}

impl Archive {
    fn open(source: &Path) -> Result<(Self, Metadata), PrismError> {
        let mut zip = ZipArchive::new(File::open(source).map_err(io(source))?)?;
        if zip.len() > MAX_ENTRIES {
            return Err(too_large());
        }
        // Every name and size is checked before anything is written
        let mut names = Vec::with_capacity(zip.len());
        let mut sizes = Vec::with_capacity(zip.len());
        let mut total = 0u64;
        let mut absolute = Vec::new();
        for i in 0..zip.len() {
            let entry = zip.by_index_raw(i)?;
            sizes.push(entry.size());
            let raw = entry.name_raw();
            if raw.starts_with(b"/")
                || raw.starts_with(b"\\")
                || matches!(raw, [drive, b':', ..] if drive.is_ascii_alphabetic())
            {
                absolute.push(String::from_utf8_lossy(raw).into_owned());
                // An empty name matches nothing below
                names.push(PathBuf::new());
                continue;
            }
            let name = entry
                .enclosed_name()
                .filter(|path| {
                    path.components()
                        .all(|c| matches!(c, std::path::Component::Normal(_)))
                })
                .ok_or_else(|| {
                    PrismError::Unsafe(format!(
                        "the archive has a path that leads out of it: {:?}",
                        String::from_utf8_lossy(entry.name_raw())
                    ))
                })?;
            total = total.saturating_add(entry.size());
            names.push(name);
        }
        if total > MAX_TOTAL {
            return Err(too_large());
        }
        // At the root of the archive or in its only directory
        let prefix = names
            .iter()
            .filter(|n| n.file_name().is_some_and(|f| f == SETTINGS))
            .filter_map(|n| n.parent())
            .filter(|p| p.components().count() <= 1)
            .min_by_key(|p| p.components().count())
            .ok_or_else(|| PrismError::Invalid(format!("no {SETTINGS} in the archive")))?
            .to_path_buf();
        let mut text = |name: &str| {
            let path = prefix.join(name);
            let index = names
                .iter()
                .position(|n| *n == path)
                .ok_or_else(|| PrismError::Invalid(format!("no {name} in the archive")))?;
            read_limited(zip.by_index(index)?, &path)
        };
        let settings = text(SETTINGS)?;
        let components = text(COMPONENTS)?;
        let mut patched = Vec::new();
        let patches = prefix.join("patches");
        for name in &names {
            if name.parent() == Some(patches.as_path())
                && name.extension().is_some_and(|e| e == "json")
                && let Some(uid) = name.file_stem().and_then(|s| s.to_str())
            {
                patched.push(uid.to_string());
            }
        }
        let game_dir = GAME_DIRS
            .iter()
            .map(|dir| prefix.join(dir))
            .find(|dir| names.iter().any(|n| n.starts_with(dir)));
        let game: Vec<(usize, PathBuf)> = match game_dir {
            Some(dir) => names
                .iter()
                .enumerate()
                .filter_map(|(i, n)| Some((i, n.strip_prefix(&dir).ok()?.to_path_buf())))
                .filter(|(_, n)| !n.as_os_str().is_empty())
                .collect(),
            None => Vec::new(),
        };
        Ok((
            Self {
                zip,
                // Not over `MAX_TOTAL`, see above
                size: game.iter().map(|(i, _)| sizes[*i]).sum(),
                game,
                absolute,
            },
            Metadata {
                settings,
                settings_file: source.join(prefix.join(SETTINGS)),
                components,
                patched,
            },
        ))
    }

    /// Extracts the game directory into `to`, or only lists what would be.
    fn copy(
        &mut self,
        to: Option<&Path>,
        skipped: &mut Vec<Skipped>,
    ) -> Result<Vec<PreviewFile>, PrismError> {
        if let Some(to) = to {
            check_space(to, self.size).map_err(io(to))?;
        }
        let mut budget = Budget::new();
        let mut files = Vec::new();
        for (index, name) in &self.game {
            let mut entry = self.zip.by_index(*index)?;
            let target = to.map(|to| to.join(name));
            if entry.is_symlink() {
                skipped.push(Skipped::Link(name.clone()));
                continue;
            }
            if entry.is_dir() {
                budget.take(0)?;
                if let Some(target) = &target {
                    std::fs::create_dir_all(target).map_err(io(target))?;
                }
                continue;
            }
            let size = entry.size();
            budget.take(size)?;
            let Some(target) = target else {
                files.push(copied(name, size));
                continue;
            };
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(io(parent))?;
            }
            // Fails on a second entry with the same name
            let mut file = File::create_new(&target).map_err(io(&target))?;
            let written =
                std::io::copy(&mut (&mut entry).take(size + 1), &mut file).map_err(io(&target))?;
            if written != size {
                return Err(PrismError::Unsafe(format!(
                    "{} is not the size the archive says",
                    name.display()
                )));
            }
            files.push(copied(name, size));
        }
        Ok(files)
    }
}

enum Source {
    Directory(Directory),
    Archive(Box<Archive>),
}

/// The source read, with its plan and the name it gets.
fn open(source: &Path, name: Option<&str>) -> Result<(Source, Plan, String), PrismError> {
    let source = musutils::fs::expand(source);
    let (mut opened, metadata) = if source.is_dir() {
        let (directory, metadata) = Directory::open(&source)?;
        (Source::Directory(directory), metadata)
    } else if source.is_file() {
        let (archive, metadata) = Archive::open(&source)?;
        (Source::Archive(Box::new(archive)), metadata)
    } else {
        return Err(PrismError::Invalid(format!(
            "{} is not a directory or a zip",
            source.display()
        )));
    };
    let mut plan = plan(&metadata)?;
    let name = match (name, &plan.name) {
        (Some(name), _) => name.to_string(),
        (None, Some(own)) => sanitize_name(own),
        (None, None) => sanitize_name(&source.file_stem().unwrap_or_default().to_string_lossy()),
    };
    if let Source::Archive(archive) = &mut opened {
        let absolute = std::mem::take(&mut archive.absolute);
        plan.skipped
            .extend(absolute.into_iter().map(Skipped::AbsolutePath));
    }
    Ok((opened, plan, name))
}

impl Instances {
    /// What [`import_prism`](Self::import_prism) would make of `source`. Writes nothing.
    pub fn preview_prism(&self, source: &Path) -> Result<ImportPreview, PrismError> {
        let (mut opened, mut plan, name) = open(source, None)?;
        let files = match &mut opened {
            Source::Directory(directory) => directory.copy(None, &mut plan.skipped)?,
            Source::Archive(archive) => archive.copy(None, &mut plan.skipped)?,
        };
        Ok(ImportPreview::new(name, plan.config, files, plan.skipped))
    }

    /// Creates an instance from the Prism Launcher or MultiMC instance at `source`,
    /// a directory or an exported zip, named `name` or like the source. An instance
    /// that cannot be launched here is refused before anything is copied, and a
    /// failure leaves nothing behind. The game is installed by `prepare`.
    pub fn import_prism(
        &self,
        source: &Path,
        name: Option<&str>,
    ) -> Result<PrismImport, PrismError> {
        let (mut opened, mut plan, name) = open(source, name)?;
        let staging = self.staging(&name)?;
        if let Source::Directory(directory) = &opened
            && let Ok(root) = self.root().canonicalize()
            && root.starts_with(&directory.root)
        {
            return Err(PrismError::Invalid(
                "the source holds the instances directory".into(),
            ));
        }
        let files = match &mut opened {
            Source::Directory(directory) => {
                directory.copy(Some(staging.path()), &mut plan.skipped)?
            }
            Source::Archive(archive) => archive.copy(Some(staging.path()), &mut plan.skipped)?,
        };
        // Its own rml.json could name any Java and command: it is discarded
        let own = staging.path().join(DEFAULT_INSTANCE_FILE);
        match std::fs::remove_file(&own) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io(&own)(e)),
            _ => {}
        }
        write_config(staging.path(), &plan.config, None)?;
        write_settings(staging.path(), &plan.launch)?;
        staging.commit()?;
        Ok(PrismImport {
            instance: self.get(&name)?,
            files: files.len(),
            skipped: plan.skipped,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_of_both_launchers_are_read() {
        let text =
            "[General]\nname=\"A \\\"b\\\"\"\nJvmArgs=-Da=b\\nx\nPath=C:\\\\x\n[UI]\nname=no\n";
        let settings = parse_settings(text);
        assert_eq!(settings["name"], "A \"b\"");
        assert_eq!(settings["JvmArgs"], "-Da=b\nx");
        assert_eq!(settings["Path"], "C:\\x");
    }

    #[test]
    fn requoted_arguments_split_back() {
        for argument in [
            "-Xss2m",
            "-Da=b c",
            "-Dq=\"x\"",
            "-Dp=C:\\dir\\",
            "-Dp=C:\\a b\\",
            "",
            "-Dx='y'",
            "a\\\"b",
        ] {
            assert_eq!(split_args(&requote(argument)).unwrap(), [argument]);
        }
    }
}
