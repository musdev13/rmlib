//! File downloads: no total time limit, retries, mirrors and hash checks.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use musutils::http::HttpError;
use sha1::Digest as _;
use tempfile::{NamedTempFile, TempPath};
use tokio::io::AsyncWriteExt;

use super::disk::Needed;

const MAX_BACKOFF: Duration = Duration::from_secs(5);
const MAX_RETRY_AFTER: u64 = 30;
const USER_AGENT: &str = concat!(
    "musdev13/rmlib/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/musdev13/rmlib)"
);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a download may stay silent; its total duration is not limited.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

tokio::task_local! {
    static BYTES: DownloadBytes;
}

/// Bytes of game and Java downloads, to be read while they run, e.g. from
/// another thread. Clones share the counts.
#[derive(Debug, Clone, Default)]
pub struct DownloadBytes(Arc<Counts>);

#[derive(Debug, Default)]
struct Counts {
    downloaded: AtomicU64,
    total: AtomicU64,
}

impl DownloadBytes {
    /// Runs `work`, such as `install_with` or `install_with_cancel`, and counts
    /// what it downloads. Downloads of tasks that `work` spawns itself are not seen.
    pub async fn track<F: Future>(&self, work: F) -> F::Output {
        BYTES.scope(self.clone(), work).await
    }

    /// Received of complete and running downloads; a failed try is taken off again.
    pub fn downloaded(&self) -> u64 {
        self.0.downloaded.load(Ordering::Relaxed)
    }

    /// Of the downloads known so far: it grows as each stage is planned.
    pub fn total(&self) -> u64 {
        self.0.total.load(Ordering::Relaxed)
    }
}

#[derive(Clone)]
pub(crate) struct Tally {
    bytes: DownloadBytes,
    /// The size is in the total already.
    announced: bool,
}

/// The bytes of one try, taken off again unless it succeeds.
struct Received {
    bytes: DownloadBytes,
    downloaded: u64,
    total: u64,
}

impl Drop for Received {
    fn drop(&mut self) {
        let counts = &self.bytes.0;
        counts
            .downloaded
            .fetch_sub(self.downloaded, Ordering::Relaxed);
        counts.total.fetch_sub(self.total, Ordering::Relaxed);
    }
}

/// Client for file downloads.
pub(crate) fn download_client() -> &'static reqwest::Client {
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// Follows no redirects: `send_guarded` does it itself.
fn guarded_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// A header for some servers only: `reqwest` would take it along on every redirect.
#[derive(Clone)]
#[cfg_attr(not(feature = "curseforge"), allow(dead_code))]
pub(crate) struct Secret {
    pub header: &'static str,
    pub value: reqwest::header::HeaderValue,
    pub is_for: fn(&reqwest::Url) -> bool,
}

const MAX_REDIRECTS: usize = 10;

async fn send_guarded(secret: &Secret, url: &str) -> reqwest::Result<reqwest::Response> {
    let mut request = guarded_client().get(url).build()?;
    let mut left = MAX_REDIRECTS;
    loop {
        if (secret.is_for)(request.url()) {
            let headers = request.headers_mut();
            headers.insert(secret.header, secret.value.clone());
        }
        let from = request.url().clone();
        let response = guarded_client().execute(request).await?;
        let next = response
            .headers()
            .get(reqwest::header::LOCATION)
            .filter(|_| response.status().is_redirection() && left > 0)
            // `to_str` is only for ASCII
            .and_then(|to| from.join(std::str::from_utf8(to.as_bytes()).ok()?).ok());
        let Some(next) = next else {
            return Ok(response);
        };
        request = guarded_client().get(next).build()?;
        left -= 1;
    }
}

#[derive(Debug)]
pub(crate) enum DownloadError {
    Request(reqwest::Error),
    Status { code: u16, url: String },
    Io(std::io::Error),
    HashMismatch { expected: String, actual: String },
    NoUrl,
}

impl fmt::Display for DownloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DownloadError::Request(e) => write!(f, "http request failed: {e}"),
            DownloadError::Status { code, url } => write!(f, "http status {code} for {url}"),
            DownloadError::Io(e) => write!(f, "io error: {e}"),
            DownloadError::HashMismatch { expected, actual } => {
                write!(f, "hash mismatch: expected {expected}, got {actual}")
            }
            DownloadError::NoUrl => write!(f, "no download URL"),
        }
    }
}

impl From<std::io::Error> for DownloadError {
    fn from(e: std::io::Error) -> Self {
        DownloadError::Io(e)
    }
}

impl From<reqwest::Error> for DownloadError {
    fn from(e: reqwest::Error) -> Self {
        DownloadError::Request(e)
    }
}

impl From<DownloadError> for HttpError {
    fn from(e: DownloadError) -> Self {
        match e {
            DownloadError::Request(e) => HttpError::Request(e),
            DownloadError::Status { code, .. } => HttpError::Status(code),
            DownloadError::Io(e) => HttpError::Io(e),
            DownloadError::HashMismatch { expected, actual } => {
                HttpError::HashMismatch { expected, actual }
            }
            DownloadError::NoUrl => HttpError::Io(std::io::Error::other("no download URL")),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Clone)]
pub(crate) struct Policy {
    pub client: reqwest::Client,
    /// Extra rounds over the URL list after the first one.
    pub retries: u32,
    /// Pause before the first retry; doubles each round.
    pub backoff: Duration,
    /// Flush every file to disk before it is handed over.
    pub sync: bool,
    /// Where the bytes are counted.
    pub bytes: Option<Tally>,
    pub secret: Option<Secret>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            client: download_client().clone(),
            retries: 3,
            backoff: Duration::from_millis(500),
            sync: true,
            bytes: None,
            secret: None,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Hashes {
    pub sha1: Option<String>,
    pub sha256: Option<String>,
    pub sha512: Option<String>,
}

enum Failure {
    /// Retrying cannot help, e.g. the disk is full.
    Local(DownloadError),
    Remote {
        error: DownloadError,
        permanent: bool,
        retry_after: Option<Duration>,
    },
}

impl From<std::io::Error> for Failure {
    fn from(e: std::io::Error) -> Self {
        Failure::Local(e.into())
    }
}

impl From<reqwest::Error> for Failure {
    fn from(e: reqwest::Error) -> Self {
        Failure::Remote {
            permanent: e.is_builder(),
            error: e.into(),
            retry_after: None,
        }
    }
}

/// A temporary file in `dir`; `private` keeps it readable by the owner only,
/// otherwise it gets the permissions of an ordinary new file.
pub(crate) fn temp_file(dir: &Path, private: bool) -> std::io::Result<NamedTempFile> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = tempfile::Builder::new();
    // The name `remove_abandoned_parts` knows, for files left by a killed process
    builder.prefix(".rmlib.part-");
    #[cfg(unix)]
    if !private {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o666));
    }
    #[cfg(not(unix))]
    let _ = private;
    builder.tempfile_in(dir)
}

/// Streams the first URL that works into a temporary file in `dir` and verifies it.
/// Returns the file, to be persisted by the caller, and its size.
pub(crate) async fn fetch(
    policy: &Policy,
    urls: &[String],
    dir: &Path,
    private: bool,
    hashes: &Hashes,
) -> Result<(TempPath, u64), DownloadError> {
    // The flag records a hash mismatch: a second one drops the URL
    let mut urls: Vec<(&str, bool)> = urls.iter().map(|url| (url.as_str(), false)).collect();
    let mut last = DownloadError::NoUrl;
    let mut backoff = policy.backoff;

    for round in 0..=policy.retries {
        let mut requested = None;
        let mut i = 0;
        while i < urls.len() {
            match attempt(policy, urls[i].0, dir, private, hashes).await {
                Ok(done) => return Ok(done),
                Err(Failure::Local(error)) => return Err(error),
                Err(Failure::Remote {
                    error,
                    permanent,
                    retry_after,
                }) => {
                    let mismatch = matches!(error, DownloadError::HashMismatch { .. });
                    let repeated = mismatch && urls[i].1;
                    urls[i].1 |= mismatch;
                    last = error;
                    requested = requested.max(retry_after);
                    if permanent || repeated {
                        urls.remove(i);
                    } else {
                        i += 1;
                    }
                }
            }
        }
        if urls.is_empty() || round == policy.retries {
            break;
        }
        tokio::time::sleep(requested.unwrap_or(backoff)).await;
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
    Err(last)
}

async fn attempt(
    policy: &Policy,
    url: &str,
    dir: &Path,
    private: bool,
    hashes: &Hashes,
) -> Result<(TempPath, u64), Failure> {
    let mut response = match &policy.secret {
        Some(secret) => send_guarded(secret, url).await?,
        None => policy.client.get(url).send().await?,
    };
    let status = response.status();
    if !status.is_success() {
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|h| h.to_str().ok()?.trim().parse::<u64>().ok())
            .map(|secs| Duration::from_secs(secs.min(MAX_RETRY_AFTER)));
        return Err(Failure::Remote {
            error: DownloadError::Status {
                code: status.as_u16(),
                url: url.to_string(),
            },
            permanent: HttpError::Status(status.as_u16()).is_permanent(),
            retry_after,
        });
    }

    // One handle per download: batches run hundreds of them at once
    let (file, temp) = temp_file(dir, private)?.into_parts();
    let mut output = tokio::fs::File::from_std(file);
    let mut sha1 = sha1::Sha1::new();
    let mut sha256 = <sha2::Sha256 as sha2::Digest>::new();
    let mut sha512 = <sha2::Sha512 as sha2::Digest>::new();
    let mut bytes = 0;
    let mut received = policy.bytes.as_ref().map(|tally| {
        let total = if tally.announced {
            0
        } else {
            response.content_length().unwrap_or(0)
        };
        tally.bytes.0.total.fetch_add(total, Ordering::Relaxed);
        Received {
            bytes: tally.bytes.clone(),
            downloaded: 0,
            total,
        }
    });
    while let Some(chunk) = response.chunk().await? {
        output.write_all(&chunk).await?;
        if hashes.sha1.is_some() {
            sha1.update(&chunk);
        }
        if hashes.sha256.is_some() {
            sha2::Digest::update(&mut sha256, &chunk);
        }
        if hashes.sha512.is_some() {
            sha2::Digest::update(&mut sha512, &chunk);
        }
        bytes += chunk.len() as u64;
        if let Some(received) = &mut received {
            let length = chunk.len() as u64;
            received
                .bytes
                .0
                .downloaded
                .fetch_add(length, Ordering::Relaxed);
            received.downloaded += length;
        }
    }
    output.flush().await?;
    if policy.sync {
        output.sync_all().await?;
    }
    drop(output);

    for (expected, actual) in [
        (&hashes.sha1, hex(&sha1.finalize())),
        (&hashes.sha256, hex(&sha2::Digest::finalize(sha256))),
        (&hashes.sha512, hex(&sha2::Digest::finalize(sha512))),
    ] {
        if let Some(expected) = expected
            && !actual.eq_ignore_ascii_case(expected)
        {
            return Err(Failure::Remote {
                error: DownloadError::HashMismatch {
                    expected: expected.clone(),
                    actual,
                },
                permanent: false,
                retry_after: None,
            });
        }
    }
    // Kept: nothing is left to take off
    if let Some(received) = &mut received {
        (received.downloaded, received.total) = (0, 0);
    }
    Ok((temp, bytes))
}

/// One file of a [`batch`].
pub(crate) struct Job {
    pub url: String,
    pub path: PathBuf,
    pub sha1: Option<String>,
    pub size: Option<u64>,
}

fn game_files() -> Policy {
    Policy {
        client: download_client().clone(),
        retries: 5,
        backoff: Duration::from_millis(200),
        // Thousands of small assets: a flush each would slow an install a lot
        sync: false,
        bytes: BYTES.try_with(Clone::clone).ok().map(|bytes| Tally {
            bytes,
            announced: false,
        }),
        secret: None,
    }
}

async fn run_job(mut policy: Policy, job: Job) -> Result<(), DownloadError> {
    if let Some(tally) = &mut policy.bytes {
        tally.announced = job.size.is_some();
    }
    let dir = match job.path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(dir)?;
    let hashes = Hashes {
        sha1: job.sha1,
        ..Default::default()
    };
    let (temp, _) = fetch(&policy, &[job.url], dir, false, &hashes).await?;
    temp.persist(&job.path).map_err(|e| e.error)?;
    Ok(())
}

/// Downloads one game file, replacing `path` only with a complete, verified one.
pub(crate) async fn to_file(
    url: String,
    path: PathBuf,
    sha1: Option<String>,
) -> Result<(), HttpError> {
    let policy = Policy {
        sync: true,
        ..game_files()
    };
    let job = Job {
        url,
        path,
        sha1,
        size: None,
    };
    Ok(run_job(policy, job).await?)
}

pub(crate) fn check_jobs(jobs: &[Job]) -> std::io::Result<()> {
    let mut needed = Needed::default();
    for job in jobs {
        needed.replace(&job.path, job.size.unwrap_or(0));
    }
    needed.check()
}

/// How many downloads of a [`batch`] failed; an error if the disk is full.
pub(crate) fn count_failures(errors: Vec<HttpError>) -> std::io::Result<usize> {
    let count = errors.len();
    let full = errors.into_iter().find_map(|error| match error {
        HttpError::Io(e) if e.kind() == std::io::ErrorKind::StorageFull => Some(e),
        _ => None,
    });
    full.map_or(Ok(count), Err)
}

/// Downloads all jobs, at most `concurrency` at once. A failure does not stop the others.
/// `on_progress(done, total, errors)` is called after every finished file.
pub(crate) async fn batch(
    jobs: Vec<Job>,
    concurrency: usize,
    mut on_progress: impl FnMut(usize, usize, usize),
) -> Result<(), Vec<HttpError>> {
    check_jobs(&jobs).map_err(|e| vec![HttpError::Io(e)])?;
    let policy = game_files();
    let total = jobs.len();
    if let Some(tally) = &policy.bytes {
        let size = jobs.iter().filter_map(|job| job.size).sum();
        tally.bytes.0.total.fetch_add(size, Ordering::Relaxed);
    }
    let mut jobs = jobs.into_iter();
    let mut running = tokio::task::JoinSet::new();
    let mut errors: Vec<HttpError> = Vec::new();
    let mut done = 0;
    loop {
        while running.len() < concurrency.max(1)
            && let Some(job) = jobs.next()
        {
            running.spawn(run_job(policy.clone(), job));
        }
        let Some(finished) = running.join_next().await else {
            break;
        };
        match finished {
            Ok(Ok(())) => {}
            Ok(Err(e)) => errors.push(e.into()),
            Err(e) => errors.push(HttpError::Io(std::io::Error::other(e))),
        }
        done += 1;
        on_progress(done, total, errors.len());
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

#[cfg(test)]
#[path = "../../tests/common/http.rs"]
pub(crate) mod test_server;

#[cfg(test)]
mod tests {
    use super::test_server::{Server, ok, status};
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn batch_retries_reports_progress_and_keeps_going_after_a_failure() {
        let server = Server::route(|n, path, stream| match path {
            "/missing" => status(stream, 404),
            "/flaky" if n < 1 => status(stream, 503),
            _ => ok(stream, b"data"),
        });
        let dir = tempfile::tempdir().unwrap();
        let job = |path: &str, name: &str| Job {
            url: server.url(path),
            path: dir.path().join(name),
            sha1: None,
            size: None,
        };
        let mut progress = Vec::new();
        let errors = batch(
            vec![
                job("/flaky", "a/one"),
                job("/missing", "two"),
                job("/ok", "three"),
            ],
            1,
            |done, total, errors| progress.push((done, total, errors)),
        )
        .await
        .unwrap_err();
        assert!(matches!(errors[..], [HttpError::Status(404)]), "{errors:?}");
        assert_eq!(progress, [(1, 3, 0), (2, 3, 1), (3, 3, 1)]);
        assert_eq!(std::fs::read(dir.path().join("a/one")).unwrap(), b"data");
        assert_eq!(std::fs::read(dir.path().join("three")).unwrap(), b"data");
        assert!(!dir.path().join("two").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn tracked_bytes_leave_out_failed_tries() {
        let server = Server::route(|n, path, stream| match path {
            "/flaky" if n < 1 => status(stream, 503),
            _ => ok(stream, b"data"),
        });
        let dir = tempfile::tempdir().unwrap();
        let job = |path: &str, name: &str, sha1: Option<&str>, size| Job {
            url: server.url(path),
            path: dir.path().join(name),
            sha1: sha1.map(str::to_string),
            size,
        };
        let jobs = vec![
            job("/flaky", "sized", None, Some(4)),
            job("/ok", "unsized", None, None),
            job("/wrong", "wrong", Some("00"), None),
        ];
        let bytes = DownloadBytes::default();
        let errors = bytes.track(batch(jobs, 2, |_, _, _| {})).await;
        assert_eq!(errors.unwrap_err().len(), 1);
        assert_eq!((bytes.downloaded(), bytes.total()), (8, 8));
        bytes
            .track(to_file(server.url("/ok"), dir.path().join("one"), None))
            .await
            .unwrap();
        assert_eq!((bytes.downloaded(), bytes.total()), (12, 12));
        // Outside `track` nothing is counted
        batch(vec![job("/ok", "other", None, None)], 1, |_, _, _| {})
            .await
            .unwrap();
        assert_eq!(bytes.total(), 12);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn batch_that_does_not_fit_downloads_nothing() {
        let server = Server::start(|_, stream| ok(stream, b"data"));
        let dir = tempfile::tempdir().unwrap();
        let job = |name: &str, size| Job {
            url: server.url("/"),
            path: dir.path().join(name),
            sha1: None,
            size,
        };
        let jobs = vec![job("small", Some(4)), job("huge", Some(1 << 60))];
        let errors = batch(jobs, 1, |_, _, _| {}).await.unwrap_err();
        let error = count_failures(errors).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::StorageFull);
        assert_eq!(server.hits(), 0);
        batch(vec![job("unknown", None)], 1, |_, _, _| {})
            .await
            .unwrap();
    }
}
