//! Modrinth downloads on top of the shared downloader.

use std::path::Path;
#[cfg(test)]
use std::time::Duration;

use tempfile::TempPath;

#[cfg(test)]
use super::client::download_client;
use super::error::ModrinthError;
#[cfg(test)]
use super::hash;
use crate::core::download::DownloadError;
pub(super) use crate::core::download::{Hashes, Policy, temp_file};

impl From<DownloadError> for ModrinthError {
    fn from(e: DownloadError) -> Self {
        match e {
            DownloadError::Request(e) => e.into(),
            DownloadError::Status { code, url } => ModrinthError::Status {
                code,
                body: format!("download failed for {url}"),
            },
            DownloadError::Io(e) => e.into(),
            DownloadError::HashMismatch { expected, actual } => {
                ModrinthError::HashMismatch { expected, actual }
            }
            DownloadError::NoUrl => ModrinthError::InvalidResponse("no download URL".to_string()),
        }
    }
}

pub(super) async fn fetch(
    policy: &Policy,
    urls: &[String],
    dir: &Path,
    private: bool,
    hashes: &Hashes,
) -> Result<(TempPath, u64), ModrinthError> {
    Ok(crate::core::download::fetch(policy, urls, dir, private, hashes).await?)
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
mod tests {
    use super::*;
    use crate::core::download::test_server::{Server, ok, status};
    use std::io::Write;

    fn policy(read_timeout: Duration) -> Policy {
        Policy {
            client: reqwest::Client::builder()
                .read_timeout(read_timeout)
                .build()
                .unwrap(),
            retries: 2,
            backoff: Duration::from_millis(1),
            sync: true,
            bytes: None,
            secret: None,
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
                let data = std::fs::read(&temp).unwrap();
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
