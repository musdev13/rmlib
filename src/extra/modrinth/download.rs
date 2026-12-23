//! File downloads: no total time limit, retries, mirrors and hash checks.

use std::path::Path;
use std::time::Duration;

use musutils::http::HttpError;
use sha1::Digest as _;
use tempfile::NamedTempFile;
use tokio::io::AsyncWriteExt;

use super::client::download_client;
use super::error::ModrinthError;
use super::hash;

const MAX_BACKOFF: Duration = Duration::from_secs(5);
const MAX_RETRY_AFTER: u64 = 30;

#[derive(Clone)]
pub(super) struct Policy {
    pub client: reqwest::Client,
    /// Extra rounds over the URL list after the first one.
    pub retries: u32,
    /// Pause before the first retry; doubles each round.
    pub backoff: Duration,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            client: download_client().clone(),
            retries: 3,
            backoff: Duration::from_millis(500),
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Hashes {
    pub sha1: Option<String>,
    pub sha256: Option<String>,
    pub sha512: Option<String>,
}

enum Failure {
    /// Retrying cannot help, e.g. the disk is full.
    Local(ModrinthError),
    Remote {
        error: ModrinthError,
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
pub(super) fn temp_file(dir: &Path, private: bool) -> std::io::Result<NamedTempFile> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = tempfile::Builder::new();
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
pub(super) async fn fetch(
    policy: &Policy,
    urls: &[String],
    dir: &Path,
    private: bool,
    hashes: &Hashes,
) -> Result<(NamedTempFile, u64), ModrinthError> {
    // The flag records a hash mismatch: a second one drops the URL
    let mut urls: Vec<(&str, bool)> = urls.iter().map(|url| (url.as_str(), false)).collect();
    let mut last = ModrinthError::InvalidResponse("no download URL".to_string());
    let mut backoff = policy.backoff;

    for round in 0..=policy.retries {
        let mut requested = None;
        let mut i = 0;
        while i < urls.len() {
            match attempt(&policy.client, urls[i].0, dir, private, hashes).await {
                Ok(done) => return Ok(done),
                Err(Failure::Local(error)) => return Err(error),
                Err(Failure::Remote {
                    error,
                    permanent,
                    retry_after,
                }) => {
                    let mismatch = matches!(error, ModrinthError::HashMismatch { .. });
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
    client: &reqwest::Client,
    url: &str,
    dir: &Path,
    private: bool,
    hashes: &Hashes,
) -> Result<(NamedTempFile, u64), Failure> {
    let mut response = client.get(url).send().await?;
    let status = response.status();
    if !status.is_success() {
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|h| h.to_str().ok()?.trim().parse::<u64>().ok())
            .map(|secs| Duration::from_secs(secs.min(MAX_RETRY_AFTER)));
        return Err(Failure::Remote {
            error: ModrinthError::Status {
                code: status.as_u16(),
                body: format!("download failed for {url}"),
            },
            permanent: HttpError::Status(status.as_u16()).is_permanent(),
            retry_after,
        });
    }

    let temp = temp_file(dir, private)?;
    let mut output = tokio::fs::File::from_std(temp.reopen()?);
    let mut sha1 = sha1::Sha1::new();
    let mut sha256 = <sha2::Sha256 as sha2::Digest>::new();
    let mut sha512 = <sha2::Sha512 as sha2::Digest>::new();
    let mut bytes = 0;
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
    }
    output.flush().await?;
    output.sync_all().await?;
    drop(output);

    for (expected, actual) in [
        (&hashes.sha1, hash::hex(&sha1.finalize())),
        (&hashes.sha256, hash::hex(&sha2::Digest::finalize(sha256))),
        (&hashes.sha512, hash::hex(&sha2::Digest::finalize(sha512))),
    ] {
        if let Some(expected) = expected
            && !actual.eq_ignore_ascii_case(expected)
        {
            return Err(Failure::Remote {
                error: ModrinthError::HashMismatch {
                    expected: expected.clone(),
                    actual,
                },
                permanent: false,
                retry_after: None,
            });
        }
    }
    Ok((temp, bytes))
}

/// Downloads `url` to `path` and verifies its SHA-512. Unlike API calls, the transfer
/// has no total time limit; transient failures are retried. `path` is replaced only
/// by a complete, verified file.
pub async fn download_to_sha512(
    url: &str,
    path: &Path,
    expected: &str,
) -> Result<(), ModrinthError> {
    let dir = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(dir)?;
    let hashes = Hashes {
        sha512: Some(expected.to_string()),
        ..Default::default()
    };
    let urls = [url.to_string()];
    let (temp, _) = fetch(&Policy::default(), &urls, dir, false, &hashes).await?;
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/common/http.rs"]
mod test_server;

#[cfg(test)]
mod tests {
    use super::test_server::{Server, ok, status};
    use super::*;
    use std::io::Write;

    fn policy(read_timeout: Duration) -> Policy {
        Policy {
            client: reqwest::Client::builder()
                .read_timeout(read_timeout)
                .build()
                .unwrap(),
            retries: 2,
            backoff: Duration::from_millis(1),
        }
    }

    fn sha1_of(bytes: &[u8]) -> Hashes {
        Hashes {
            sha1: Some(hash::sha1_bytes(bytes)),
            ..Default::default()
        }
    }

    async fn get(
        policy: &Policy,
        urls: &[String],
        hashes: &Hashes,
    ) -> Result<Vec<u8>, ModrinthError> {
        let dir = tempfile::tempdir().unwrap();
        let result = fetch(policy, urls, dir.path(), false, hashes).await;
        match result {
            Ok((temp, bytes)) => {
                let data = std::fs::read(temp.path()).unwrap();
                assert_eq!(data.len() as u64, bytes);
                Ok(data)
            }
            Err(e) => {
                assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
                Err(e)
            }
        }
    }

    #[test]
    fn downloads_have_no_total_timeout_and_api_calls_do() {
        let downloads = format!("{:?}", download_client());
        assert!(!downloads.contains("TotalTimeout"), "{downloads}");
        assert!(downloads.contains("read_timeout: 30s"), "{downloads}");
        let api = format!("{:?}", super::super::client::client());
        assert!(api.contains("TotalTimeout: 30s"), "{api}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn slow_but_steady_transfer_outlives_the_read_timeout() {
        let server = Server::start(|_, stream| {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\n");
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(100));
                let _ = stream.write_all(b"x");
            }
        });
        let data = get(
            &policy(Duration::from_millis(500)),
            &[server.url("/a")],
            &Hashes::default(),
        )
        .await
        .unwrap();
        assert_eq!(data, b"xxxxxxxx");
        assert_eq!(server.hits(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn stalled_transfer_is_retried() {
        let server = Server::start(|n, stream| {
            if n == 0 {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nda");
                std::thread::sleep(Duration::from_millis(800));
            } else {
                ok(stream, b"data");
            }
        });
        let data = get(
            &policy(Duration::from_millis(200)),
            &[server.url("/a")],
            &sha1_of(b"data"),
        )
        .await
        .unwrap();
        assert_eq!(data, b"data");
        assert_eq!(server.hits(), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn transient_statuses_truncation_and_bad_hashes_are_retried() {
        for first in [500u16, 429, 408, 0, 1] {
            let server = Server::start(move |n, stream| match (n, first) {
                (0, 0) => {
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nda");
                }
                (0, 1) => ok(stream, b"wrong"),
                (0, code) => status(stream, code),
                _ => ok(stream, b"data"),
            });
            let data = get(
                &policy(Duration::from_secs(5)),
                &[server.url("/a")],
                &sha1_of(b"data"),
            )
            .await
            .unwrap();
            assert_eq!(data, b"data", "{first}");
            assert_eq!(server.hits(), 2, "{first}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn next_url_is_tried_and_missing_files_are_not_retried() {
        let server = Server::start(|_, stream| status(stream, 404));
        let mirror = Server::start(|_, stream| ok(stream, b"data"));
        let policy = policy(Duration::from_secs(5));
        let urls = [server.url("/a"), mirror.url("/a")];
        let data = get(&policy, &urls, &sha1_of(b"data")).await.unwrap();
        assert_eq!(data, b"data");
        assert_eq!((server.hits(), mirror.hits()), (1, 1));

        let error = get(&policy, &urls[..1], &Hashes::default())
            .await
            .unwrap_err();
        assert!(matches!(error, ModrinthError::Status { code: 404, .. }));
        assert_eq!(server.hits(), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_url_with_wrong_content_is_retried_only_once() {
        let server = Server::start(|_, stream| ok(stream, b"wrong"));
        let error = get(
            &policy(Duration::from_secs(5)),
            &[server.url("/a")],
            &sha1_of(b"data"),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, ModrinthError::HashMismatch { .. }));
        assert_eq!(server.hits(), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn retries_are_bounded() {
        let server = Server::start(|_, stream| status(stream, 503));
        let error = get(
            &policy(Duration::from_secs(5)),
            &[server.url("/a")],
            &Hashes::default(),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, ModrinthError::Status { code: 503, .. }));
        assert_eq!(server.hits(), 3);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn download_to_sha512_replaces_only_with_verified_data() {
        let server = Server::start(|n, stream| {
            if n == 0 {
                status(stream, 502);
            } else {
                ok(stream, b"data");
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/file.jar");
        download_to_sha512(&server.url("/a"), &path, &hash::sha512_bytes(b"data"))
            .await
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"data");

        let error = download_to_sha512(&server.url("/a"), &path, &hash::sha512_bytes(b"other"))
            .await
            .unwrap_err();
        assert!(matches!(error, ModrinthError::HashMismatch { .. }));
        assert_eq!(std::fs::read(&path).unwrap(), b"data");
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
    }
}
