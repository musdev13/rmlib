//! The multiplayer server list of a game directory, `<game dir>/servers.dat`.
//!
//! Only what is changed differs after a rewrite: unknown tags, their types and
//! the bytes of their strings are kept.

mod error;

use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use base64::Engine;

use crate::core::run::ServerAddress;
#[cfg(feature = "instances")]
use crate::extra::instances::Instance;

use crate::extra::nbt::{self, Entries, Tag};
pub use error::ServerError;

const MAX_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Server {
    /// Its place in the file, from 1.
    pub index: usize,
    pub name: String,
    pub address: String,
    /// The game does not show it in its list.
    pub hidden: bool,
    /// A PNG in base64, as the file has it.
    pub icon: Option<String>,
}

impl Server {
    /// The icon's PNG bytes, if it has one that is valid base64.
    pub fn icon_png(&self) -> Option<Vec<u8>> {
        base64::engine::general_purpose::STANDARD
            .decode(self.icon.as_deref()?)
            .ok()
    }
}

/// The server list of one game directory.
#[derive(Debug, Clone)]
pub struct Servers {
    game_dir: PathBuf,
}

/// The whole file.
struct File {
    name: Vec<u8>,
    root: Entries,
    /// Where `servers` is in `root`.
    at: usize,
}

impl File {
    fn entries(&self) -> &[Tag] {
        match &self.root[self.at].1 {
            Tag::List(_, items) => items,
            _ => &[],
        }
    }

    fn servers(&self) -> Vec<Server> {
        let items = self.entries().iter().enumerate();
        items
            .filter_map(|(at, item)| {
                let Tag::Compound(entries) = item else {
                    return None;
                };
                // As the game does, the last of a repeated name counts
                let get = |key: &str| {
                    let found = entries.iter().rev().find(|e| e.0 == key.as_bytes());
                    found.map(|e| &e.1)
                };
                let text = |key| match get(key) {
                    Some(Tag::String(text)) => Some(nbt::decode(text)),
                    _ => None,
                };
                Some(Server {
                    index: at + 1,
                    name: text("name").unwrap_or_default(),
                    address: text("ip").unwrap_or_default(),
                    hidden: matches!(get("hidden"), Some(Tag::Raw(nbt::BYTE, b)) if b[..] != [0]),
                    icon: text("icon"),
                })
            })
            .collect()
    }
}

fn describe(server: &Server) -> String {
    format!("{}: {:?} {:?}", server.index, server.name, server.address)
}

impl Servers {
    /// The list in `<game_dir>/servers.dat`.
    pub fn at(game_dir: impl Into<PathBuf>) -> Self {
        Self {
            game_dir: game_dir.into(),
        }
    }

    #[cfg(feature = "instances")]
    pub fn of(instance: &Instance) -> Self {
        Self::at(&instance.dir)
    }

    /// The `servers.dat` file.
    pub fn path(&self) -> PathBuf {
        self.game_dir.join("servers.dat")
    }

    /// In the order of the file, hidden ones included. Without the file there
    /// are none.
    pub fn list(&self) -> Result<Vec<Server>, ServerError> {
        Ok(self.read()?.servers())
    }

    /// The one server with this name, address or index.
    pub fn find(&self, selector: &str) -> Result<Server, ServerError> {
        select(self.list()?, selector)
    }

    /// Adds a server at the end of the list, making the file if there is none.
    pub fn add(&self, name: &str, address: &str) -> Result<Server, ServerError> {
        let fits = |text: &str| nbt::encode(text).len() <= usize::from(u16::MAX);
        if name.trim().is_empty() || name.chars().any(char::is_control) || !fits(name) {
            return Err(ServerError::InvalidName(name.to_string()));
        }
        if address.parse::<ServerAddress>().is_err() || !fits(address) {
            return Err(ServerError::InvalidAddress(address.to_string()));
        }
        self.check_not_running()?;
        let mut file = self.read()?;
        let Tag::List(of, items) = &mut file.root[file.at].1 else {
            return Err(self.corrupt("'servers' is not a list"));
        };
        *of = nbt::COMPOUND;
        let text = |key: &str, value: &str| (nbt::encode(key), Tag::String(nbt::encode(value)));
        items.push(Tag::Compound(vec![
            text("name", name),
            text("ip", address),
            (nbt::encode("hidden"), Tag::Raw(nbt::BYTE, vec![0])),
        ]));
        let index = items.len();
        self.write(&file)?;
        Ok(Server {
            index,
            name: name.to_string(),
            address: address.to_string(),
            hidden: false,
            icon: None,
        })
    }

    /// Removes the one server with this name, address or index.
    pub fn remove(&self, selector: &str) -> Result<Server, ServerError> {
        self.check_not_running()?;
        let file = self.read()?;
        let server = select(file.servers(), selector)?;
        self.take(file, server)
    }

    /// Removes the server at `index`, if it still has this name and address.
    pub fn remove_at(
        &self,
        index: usize,
        name: &str,
        address: &str,
    ) -> Result<Server, ServerError> {
        self.check_not_running()?;
        let file = self.read()?;
        let server = file
            .servers()
            .into_iter()
            .find(|s| s.index == index && s.name == name && s.address == address)
            .ok_or(ServerError::Changed(index))?;
        self.take(file, server)
    }

    fn take(&self, mut file: File, server: Server) -> Result<Server, ServerError> {
        if let Tag::List(_, items) = &mut file.root[file.at].1 {
            items.remove(server.index - 1);
        }
        self.write(&file)?;
        Ok(server)
    }

    /// Only games that rml started for an instance can be told apart.
    fn check_not_running(&self) -> Result<(), ServerError> {
        #[cfg(feature = "instances")]
        if crate::extra::instances::running(&self.game_dir) {
            return Err(ServerError::Running(self.game_dir.clone()));
        }
        Ok(())
    }

    fn corrupt(&self, reason: &str) -> ServerError {
        ServerError::Corrupt {
            path: self.path(),
            reason: reason.to_string(),
        }
    }

    fn read(&self) -> Result<File, ServerError> {
        let path = self.path();
        let (name, mut root) = match read_bytes(&path) {
            Ok(Some(bytes)) if bytes.len() as u64 > MAX_BYTES => {
                return Err(self.corrupt("too large"));
            }
            Ok(Some(bytes)) => nbt::read(&bytes).map_err(|reason| self.corrupt(reason))?,
            Ok(None) => (Vec::new(), Vec::new()),
            Err(e) => return Err(ServerError::io(&path)(e)),
        };
        let at = match root.iter().rposition(|e| e.0 == b"servers") {
            Some(at) => at,
            None => {
                root.push((b"servers".to_vec(), Tag::List(nbt::END, Vec::new())));
                root.len() - 1
            }
        };
        match &root[at].1 {
            Tag::List(nbt::COMPOUND, _) => {}
            Tag::List(_, items) if items.is_empty() => {}
            _ => return Err(self.corrupt("'servers' is not a list of servers")),
        }
        Ok(File { name, root, at })
    }

    fn write(&self, file: &File) -> Result<(), ServerError> {
        let path = self.path();
        let bytes = nbt::write(&file.name, &file.root);
        if bytes.len() as u64 > MAX_BYTES {
            return Err(self.corrupt("too large"));
        }
        // A link, say to a list shared by instances, stays one
        let target = match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_symlink() => {
                fs::canonicalize(&path).map_err(ServerError::io(&path))?
            }
            _ => path,
        };
        musutils::fs::write_atomic(&target, bytes).map_err(ServerError::io(&target))
    }
}

/// `None` without the file; one byte more than is allowed at most.
fn read_bytes(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    // Never a pipe: reading one could block
    if !metadata.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    let mut bytes = Vec::new();
    let file = fs::File::open(path)?;
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

fn select(servers: Vec<Server>, selector: &str) -> Result<Server, ServerError> {
    let index = selector.parse::<usize>().ok();
    let mut found: Vec<Server> = servers
        .into_iter()
        .filter(|s| s.name == selector || s.address == selector || Some(s.index) == index)
        .collect();
    match found.len() {
        0 => Err(ServerError::NotFound(selector.to_string())),
        1 => Ok(found.remove(0)),
        _ => Err(ServerError::Ambiguous {
            selector: selector.to_string(),
            matches: found.iter().map(describe).collect(),
        }),
    }
}
