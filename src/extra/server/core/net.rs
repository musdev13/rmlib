//! Where the cores come from, and the directory in which their files are gathered.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use md5::Md5;
use musutils::http::HttpError;
use serde::Deserialize;
use serde_json::Value;
use sha1::{Digest, Sha1};

use crate::core::disk::check_space;
use crate::core::download::{Hashes, Policy, fetch};

/// What went wrong, without the name of the core.
pub(super) type Failure = String;

const TRIES: u32 = 3;
const TIME: Duration = Duration::from_secs(60);

/// The addresses, without a slash at the end.
#[derive(Clone)]
pub(in crate::extra::server) struct Sources {
    /// Of PaperMC.
    pub fill: String,
    pub purpur: String,
    pub fabric: String,
    pub quilt: String,
    pub neoforge: String,
    pub forge: String,
}

impl Default for Sources {
    fn default() -> Self {
        Self {
            fill: "https://fill.papermc.io/v3".into(),
            purpur: "https://api.purpurmc.org/v2".into(),
            fabric: crate::extra::fabric_meta::FABRIC.api.into(),
            quilt: crate::extra::fabric_meta::QUILT.api.into(),
            neoforge: crate::extra::neoforge_meta::MAVEN_URL.into(),
            forge: crate::extra::forge_meta::MAVEN_URL.into(),
        }
    }
}

/// PaperMC refuses clients that do not say what they are.
fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(concat!("rmlib/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_default()
    })
}

/// `base` and the parts after it, each of which stays one part.
pub(super) fn address(base: &str, parts: &[&str]) -> Result<String, Failure> {
    let mut url = reqwest::Url::parse(base).map_err(|e| format!("{base}: {e}"))?;
    url.path_segments_mut()
        .map_err(|()| format!("{base} is not an address"))?
        .extend(parts);
    Ok(url.into())
}

/// The text at `url`; `None` if there is nothing.
pub(super) async fn text(url: &str) -> Result<Option<String>, Failure> {
    let mut last = String::new();
    for attempt in 0..TRIES {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(500) * attempt).await;
        }
        let answer = async {
            let response = client().get(url).timeout(TIME).send().await?;
            let status = response.status();
            Ok::<_, reqwest::Error>((status, response.text().await?))
        };
        match answer.await {
            Ok((status, text)) if status.is_success() => return Ok(Some(text)),
            // Fabric answers so for a version it does not know
            Ok((status, _)) if matches!(status.as_u16(), 400 | 404) => return Ok(None),
            Ok((status, _)) => {
                last = format!("http status {status} for {url}");
                if HttpError::Status(status.as_u16()).is_permanent() {
                    break;
                }
            }
            Err(e) => last = format!("http request failed: {e}"),
        }
    }
    Err(last)
}

pub(super) async fn json(url: &str) -> Result<Option<Value>, Failure> {
    let Some(text) = text(url).await? else {
        return Ok(None);
    };
    let json = serde_json::from_str(&text);
    json.map(Some).map_err(|e| format!("{url}: {e}"))
}

/// A checksum file of a Maven repository, some of which name the file after it.
async fn checksum(url: &str, length: usize) -> Result<Option<String>, Failure> {
    let Some(text) = text(url).await? else {
        return Ok(None);
    };
    match text.split_whitespace().next() {
        Some(sum) if sum.len() == length && sum.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Ok(Some(sum.to_string()))
        }
        _ => Err(format!("{url} is not a checksum")),
    }
}

/// The hashes that a Maven repository has beside `url`.
pub(super) async fn maven_hashes(url: &str) -> Result<Sums, Failure> {
    let mut sums = Sums {
        sha256: checksum(&format!("{url}.sha256"), 64).await?,
        ..Sums::default()
    };
    if sums.sha256.is_none() {
        sums.sha1 = checksum(&format!("{url}.sha1"), 40).await?;
    }
    if sums.is_empty() {
        return Err(format!("no checksum for {url}"));
    }
    Ok(sums)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub(in crate::extra::server) struct Sums {
    pub sha1: Option<String>,
    pub sha256: Option<String>,
    /// Only where nothing better is offered.
    pub md5: Option<String>,
}

impl Sums {
    pub fn is_empty(&self) -> bool {
        self.sha1.is_none() && self.sha256.is_none() && self.md5.is_none()
    }

    /// Whether the file at `path` has them, all that there are and at least one.
    fn fit(&self, path: &Path) -> bool {
        let equal = |sum: &Option<String>, actual: fn(&Path) -> Option<String>| {
            sum.as_ref()
                .is_none_or(|sum| actual(path).is_some_and(|a| a.eq_ignore_ascii_case(sum)))
        };
        !self.is_empty()
            && equal(&self.sha1, hash::<Sha1>)
            && equal(&self.sha256, |path| {
                let mut hash = <sha2::Sha256 as sha2::Digest>::new();
                std::io::copy(&mut std::fs::File::open(path).ok()?, &mut hash).ok()?;
                Some(hex(&sha2::Digest::finalize(hash)))
            })
            && equal(&self.md5, hash::<Md5>)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hash<D: Digest>(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut digest = D::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match std::io::Read::read(&mut file, &mut buffer).ok()? {
            0 => return Some(hex(&digest.finalize())),
            n => digest.update(&buffer[..n]),
        }
    }
}

pub(in crate::extra::server) fn sha1(path: &Path) -> Option<String> {
    hash::<Sha1>(path)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::extra::server) struct RemoteFile {
    pub url: String,
    pub sums: Sums,
    pub size: Option<u64>,
}

/// A directory in that of the server, with the new files at the same places as there.
/// It is removed with whatever is still in it.
pub(in crate::extra::server) struct Stage {
    server: PathBuf,
    dir: tempfile::TempDir,
    /// All files of the core, also those that are in their place already.
    pub files: Vec<String>,
}

const PREFIX: &str = ".rml-install-";

impl Stage {
    pub fn new(server: &Path) -> std::io::Result<Self> {
        remove_abandoned(server);
        let dir = tempfile::Builder::new().prefix(PREFIX).tempdir_in(server)?;
        Ok(Self {
            server: server.to_path_buf(),
            dir,
            files: Vec::new(),
        })
    }

    pub fn path(&self, file: &str) -> PathBuf {
        self.dir.path().join(file)
    }

    pub fn server_path(&self, file: &str) -> PathBuf {
        self.server.join(file)
    }

    /// Leaves the directory there for good, under a name that is not swept away.
    pub fn keep(self) -> PathBuf {
        let dir = self.dir.keep();
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        let kept = self.server.join(name.replace(PREFIX, ".rml-kept-"));
        match std::fs::rename(&dir, &kept) {
            Ok(()) => kept,
            Err(_) => dir,
        }
    }

    /// Downloads `from`, unless the server has that very file at `file` already.
    pub async fn fetch(&mut self, from: &RemoteFile, file: &str) -> Result<(), Failure> {
        // What is loaded as code is never taken unchecked
        if from.sums.is_empty() {
            return Err(format!("no checksum for {}", from.url));
        }
        if !from.url.starts_with("https://") && !is_local(&from.url) {
            return Err(format!("{} is not a secure address", from.url));
        }
        if !crate::core::safe_relative(file) {
            return Err(format!("unsafe path {file:?}"));
        }
        let fits = |path: PathBuf| {
            let sums = from.sums.clone();
            async move {
                let done = tokio::task::spawn_blocking(move || sums.fit(&path)).await;
                done.unwrap_or(false)
            }
        };
        let there = self.server_path(file);
        let length = there.metadata().map(|m| m.len()).ok();
        let same_size = from.size.is_none_or(|size| Some(size) == length);
        if !same_size || !fits(there).await {
            let target = self.path(file);
            let dir = target.parent().unwrap_or(self.dir.path());
            check_space(dir, from.size.unwrap_or(0)).map_err(|e| format!("{file}: {e}"))?;
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let policy = Policy {
                client: client().clone(),
                ..Policy::default()
            };
            let hashes = Hashes {
                sha1: from.sums.sha1.clone(),
                sha256: from.sums.sha256.clone(),
                ..Hashes::default()
            };
            let urls = [from.url.clone()];
            let (temp, bytes) = fetch(&policy, &urls, dir, false, &hashes)
                .await
                .map_err(|e| format!("{file}: {e}"))?;
            if let Some(size) = from.size
                && size != bytes
            {
                return Err(format!("{file}: expected {size} bytes, got {bytes}"));
            }
            if from.sums.md5.is_some() && !fits(temp.to_path_buf()).await {
                return Err(format!("{file}: hash mismatch"));
            }
            temp.persist(&target)
                .map_err(|e| format!("{}: {}", target.display(), e.error))?;
        }
        self.files.push(file.to_string());
        Ok(())
    }
}

/// On this computer, as in the tests.
fn is_local(url: &str) -> bool {
    url.starts_with("http://127.0.0.1:")
}

/// What a killed install left. Another one may be running, so only what is old.
fn remove_abandoned(server: &Path) {
    let old = |entry: &std::fs::DirEntry| {
        let modified = entry.metadata().and_then(|m| m.modified()).ok();
        let age = modified.and_then(|time| time.elapsed().ok());
        age.is_some_and(|age| age > Duration::from_secs(86_400))
    };
    for entry in std::fs::read_dir(server).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(PREFIX)
            && entry.file_type().is_ok_and(|t| t.is_dir())
            && old(&entry)
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}
