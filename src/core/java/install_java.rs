use std::path::{Path, PathBuf};

use super::find_java::find_java;
use super::java_requirement::JavaRequirement;
use super::java_source::{JavaProvider, JavaSource, java_source, java_source_for};
use super::runtime_dir::component_dir;
use super::{mojang, temurin};
use crate::core::terminal::printable;
use crate::core::version::ErrorType;
use crate::core::version::install::{InstallEvent, InstallStage};

const MOJANG_RUNTIMES_URL: &str = "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const ADOPTIUM_API_URL: &str = "https://api.adoptium.net/v3/assets/latest";

/// `on_event` runs on the task awaiting this future, never concurrently
pub async fn install_java<F>(
    req: &JavaRequirement,
    runtime_path: &Path,
    soft: bool,
    max_concurrent: usize,
    on_event: F,
) -> Result<PathBuf, ErrorType>
where
    F: Fn(InstallEvent) + Send + Sync,
{
    let (os, arch) = (musutils::os::get_os(), musutils::os::get_arch());
    let source = java_source(os, arch)
        .ok_or_else(|| ErrorType::Java(format!("no Java builds for {os} {arch}; set java_path")))?;
    let urls = (MOJANG_RUNTIMES_URL, ADOPTIUM_API_URL);
    install_from(
        source,
        urls,
        req,
        runtime_path,
        soft,
        max_concurrent,
        &on_event,
    )
    .await
}

pub(crate) async fn install_java_with_provider<F>(
    provider: JavaProvider,
    req: &JavaRequirement,
    runtime_path: &Path,
    soft: bool,
    max_concurrent: usize,
    on_event: F,
) -> Result<PathBuf, ErrorType>
where
    F: Fn(InstallEvent) + Send + Sync,
{
    let (os, arch) = (musutils::os::get_os(), musutils::os::get_arch());
    let source = java_source_for(provider, os, arch).ok_or_else(|| {
        ErrorType::Java(format!("{provider:?} has no Java builds for {os} {arch}"))
    })?;
    install_from(
        source,
        (MOJANG_RUNTIMES_URL, ADOPTIUM_API_URL),
        req,
        runtime_path,
        soft,
        max_concurrent,
        &on_event,
    )
    .await
}

// Sources and URLs are parameters so tests can serve them locally
pub(crate) async fn install_from(
    source: JavaSource,
    (mojang_url, adoptium_url): (&str, &str),
    req: &JavaRequirement,
    runtime_path: &Path,
    soft: bool,
    max_concurrent: usize,
    on_event: &(dyn Fn(InstallEvent) + Send + Sync),
) -> Result<PathBuf, ErrorType> {
    on_event(InstallEvent::Stage {
        stage: InstallStage::Java,
    });
    let _lock = crate::core::dir_lock::shared(&[runtime_path]).await;
    let dir = component_dir(runtime_path, &req.component)
        .ok_or_else(|| ErrorType::Java(format!("invalid Java component '{}'", req.component)))?;
    eprintln!(
        "{}: installing Java {} ({})...",
        musutils::types::Status::Task.as_colored_str(),
        req.major,
        req.component
    );
    match source {
        JavaSource::Mojang(platforms) => {
            mojang::install(
                mojang_url,
                platforms,
                req,
                &dir,
                soft,
                max_concurrent,
                on_event,
            )
            .await?
        }
        JavaSource::Temurin { os, arch } => {
            temurin::install(adoptium_url, os, arch, req, &dir, soft, on_event).await?
        }
    }
    let java = find_java(&req.component, runtime_path)
        .ok_or_else(|| ErrorType::Java(format!("no java executable in {}", dir.display())))?;
    eprintln!(
        "{}: Java is ready: {}",
        musutils::types::Status::Ok.as_colored_str(),
        printable(java.display())
    );
    Ok(java)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::Mutex;

    use serde_json::json;
    use sha1::{Digest as _, Sha1};
    use sha2::{Digest, Sha256};

    use super::*;

    const JAVA: &str = if cfg!(windows) {
        "bin/java.exe"
    } else {
        "bin/java"
    };

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rmlib_java_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    // Answers GET requests whose path starts with a route prefix, everything else with 404
    fn serve(listener: TcpListener, routes: Vec<(String, Vec<u8>)>) {
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request_line = String::new();
                reader.read_line(&mut request_line).unwrap();
                let mut header = String::new();
                while reader.read_line(&mut header).unwrap() > 2 {
                    header.clear();
                }
                let path = request_line.split(' ').nth(1).unwrap_or_default();
                let body = routes.iter().find(|(p, _)| path.starts_with(p.as_str()));
                let response = match body {
                    Some((_, body)) => {
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        [head.as_bytes(), body].concat()
                    }
                    None => {
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_vec()
                    }
                };
                stream.write_all(&response).unwrap();
            }
        });
    }

    fn requirement(major: u32) -> JavaRequirement {
        JavaRequirement {
            component: "java-runtime-delta".to_string(),
            major,
        }
    }

    fn mojang_server(files: serde_json::Value) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let runtimes = json!({
            "test-x64": { "java-runtime-delta": [{
                "manifest": { "url": format!("{url}/manifest.json") },
                "version": { "name": "21.0.1" }
            }] },
            "test-arm64": { "java-runtime-delta": [] }
        });
        let files = files.to_string().replace("{url}", &url);
        serve(
            listener,
            vec![
                ("/all.json".to_string(), runtimes.to_string().into_bytes()),
                ("/manifest.json".to_string(), files.into_bytes()),
                ("/java".to_string(), b"java".to_vec()),
            ],
        );
        url
    }

    #[tokio::test]
    async fn mojang_install_uses_first_platform_with_the_component() {
        let java_sha1 = hex(&Sha1::new().chain_update(b"java").finalize());
        let url = mojang_server(json!({ "files": {
            "bin": { "type": "directory" },
            JAVA: { "type": "file", "executable": true,
                "downloads": { "raw": { "url": "{url}/java", "sha1": java_sha1 } } },
            "lib/a.txt": { "type": "file",
                "downloads": { "raw": { "url": "{url}/java", "sha1": java_sha1 } } }
        } }));
        let runtime = temp_dir("mojang");
        let events = Mutex::new(Vec::new());

        let java = install_from(
            JavaSource::Mojang(&["test-arm64", "test-x64"]),
            (&format!("{url}/all.json"), ""),
            &requirement(21),
            &runtime,
            true,
            4,
            &|e| events.lock().unwrap().push(e),
        )
        .await
        .unwrap();

        assert_eq!(java, runtime.join("java-runtime-delta").join(JAVA));
        assert_eq!(std::fs::read(&java).unwrap(), b"java");
        let version = runtime.join("java-runtime-delta").join(".version");
        assert_eq!(std::fs::read_to_string(version).unwrap(), "21.0.1");
        let events = events.into_inner().unwrap();
        assert_eq!(
            events.first(),
            Some(&InstallEvent::Stage {
                stage: InstallStage::Java
            })
        );
        assert_eq!(
            events.last(),
            Some(&InstallEvent::Progress {
                stage: InstallStage::Java,
                done: 2,
                total: 2,
                errors: 0
            })
        );

        // Installed: soft skips the manifest and the files
        std::fs::remove_file(runtime.join("java-runtime-delta/lib/a.txt")).unwrap();
        install_from(
            JavaSource::Mojang(&["test-x64"]),
            (&format!("{url}/all.json"), ""),
            &requirement(21),
            &runtime,
            true,
            4,
            &|_| {},
        )
        .await
        .unwrap();
        assert!(!runtime.join("java-runtime-delta/lib/a.txt").exists());
        let _ = std::fs::remove_dir_all(&runtime);
    }

    #[tokio::test]
    async fn mojang_install_rejects_paths_outside_the_runtime() {
        let url = mojang_server(json!({ "files": {
            "../evil": { "type": "file",
                "downloads": { "raw": { "url": "{url}/java" } } }
        } }));
        let runtime = temp_dir("mojang_unsafe");

        let err = install_from(
            JavaSource::Mojang(&["test-x64"]),
            (&format!("{url}/all.json"), ""),
            &requirement(21),
            &runtime,
            true,
            4,
            &|_| {},
        )
        .await
        .unwrap_err();

        assert!(matches!(err, ErrorType::Java(_)), "got: {err}");
        assert!(!runtime.join("evil").exists());
        let _ = std::fs::remove_dir_all(&runtime);
    }

    #[tokio::test]
    async fn mojang_install_without_the_component_errors() {
        let url = mojang_server(json!({ "files": {} }));
        let runtime = temp_dir("mojang_missing");

        let err = install_from(
            JavaSource::Mojang(&["test-arm64"]),
            (&format!("{url}/all.json"), ""),
            &requirement(21),
            &runtime,
            true,
            4,
            &|_| {},
        )
        .await
        .unwrap_err();

        assert!(err.to_string().contains("set java_path"), "got: {err}");
    }

    #[tokio::test]
    async fn mojang_soft_install_replaces_cut_off_files() {
        let java_sha1 = hex(&Sha1::new().chain_update(b"java").finalize());
        let url = mojang_server(json!({ "files": {
            JAVA: { "type": "file", "downloads": { "raw":
                { "url": "{url}/java", "sha1": java_sha1, "size": 4 } } },
            "lib/a.txt": { "type": "file", "downloads": { "raw":
                { "url": "{url}/java", "sha1": java_sha1, "size": 4 } } }
        } }));
        let runtime = temp_dir("mojang_resume");
        let dir = runtime.join("java-runtime-delta");
        // An interrupted install: no .version, one whole file and one cut off
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        std::fs::write(dir.join(JAVA), b"ja").unwrap();
        std::fs::write(dir.join("lib/a.txt"), b"java").unwrap();
        let events = Mutex::new(Vec::new());

        install_from(
            JavaSource::Mojang(&["test-x64"]),
            (&format!("{url}/all.json"), ""),
            &requirement(21),
            &runtime,
            true,
            4,
            &|e| events.lock().unwrap().push(e),
        )
        .await
        .unwrap();

        assert_eq!(std::fs::read(dir.join(JAVA)).unwrap(), b"java");
        assert_eq!(
            events.into_inner().unwrap().last(),
            Some(&InstallEvent::Progress {
                stage: InstallStage::Java,
                done: 1,
                total: 1,
                errors: 0
            })
        );
        let _ = std::fs::remove_dir_all(&runtime);
    }

    #[tokio::test]
    async fn mojang_reinstall_downloads_only_changed_files() {
        let java_sha1 = hex(&Sha1::new().chain_update(b"java").finalize());
        let entry = json!({ "type": "file", "downloads": { "raw":
            { "url": "{url}/java", "sha1": java_sha1, "size": 4 } } });
        let url = mojang_server(json!({ "files": {
            JAVA: entry, "lib/a.txt": entry, "lib/b.txt": entry
        } }));
        let runtime = temp_dir("mojang_reinstall");
        let dir = runtime.join("java-runtime-delta");
        let install = async || {
            let downloaded = Mutex::new(0);
            install_from(
                JavaSource::Mojang(&["test-x64"]),
                (&format!("{url}/all.json"), ""),
                &requirement(21),
                &runtime,
                false,
                4,
                &|e| {
                    if let InstallEvent::Progress { done, .. } = e {
                        *downloaded.lock().unwrap() = done;
                    }
                },
            )
            .await
            .unwrap();
            downloaded.into_inner().unwrap()
        };

        assert_eq!(install().await, 3);
        assert_eq!(mojang::check_files(&dir), (vec![], vec![]));
        assert_eq!(install().await, 0);

        std::fs::write(dir.join("lib/a.txt"), b"evil").unwrap();
        std::fs::remove_file(dir.join("lib/b.txt")).unwrap();
        assert_eq!(
            mojang::check_files(&dir),
            (vec![dir.join("lib/b.txt")], vec![dir.join("lib/a.txt")])
        );
        assert_eq!(install().await, 2);
        assert_eq!(std::fs::read(dir.join("lib/a.txt")).unwrap(), b"java");
        assert_eq!(mojang::check_files(&dir), (vec![], vec![]));
        let _ = std::fs::remove_dir_all(&runtime);
    }

    #[tokio::test]
    async fn mojang_reinstall_does_not_touch_an_unchanged_runtime() {
        let java_sha1 = hex(&Sha1::new().chain_update(b"java").finalize());
        let url = mojang_server(json!({ "files": {
            JAVA: { "type": "file", "downloads": { "raw":
                { "url": "{url}/missing", "sha1": java_sha1, "size": 4 } } }
        } }));
        let runtime = temp_dir("mojang_unchanged");
        let dir = runtime.join("java-runtime-delta");
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::write(dir.join(JAVA), b"java").unwrap();
        std::fs::write(dir.join(".version"), "21.0.1").unwrap();
        let part = dir.join("bin/.java.part-1-0");
        std::fs::write(&part, b"ja").unwrap();
        let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        let file = std::fs::File::options().write(true).open(&part).unwrap();
        file.set_modified(hour_ago).unwrap();
        drop(file);

        let java = install_from(
            JavaSource::Mojang(&["test-x64"]),
            (&format!("{url}/all.json"), ""),
            &requirement(21),
            &runtime,
            false,
            4,
            &|_| {},
        )
        .await
        .unwrap();

        assert_eq!(java, dir.join(JAVA));
        assert!(!part.exists());
        let _ = std::fs::remove_dir_all(&runtime);
    }

    #[tokio::test]
    async fn mojang_install_rejects_links_outside_the_runtime() {
        let url = mojang_server(json!({ "files": {
            "bin/evil": { "type": "link", "target": "../../outside" }
        } }));
        let runtime = temp_dir("mojang_link");

        let err = install_from(
            JavaSource::Mojang(&["test-x64"]),
            (&format!("{url}/all.json"), ""),
            &requirement(21),
            &runtime,
            true,
            4,
            &|_| {},
        )
        .await
        .unwrap_err();

        assert!(err.to_string().contains("unsafe link"), "got: {err}");
        let _ = std::fs::remove_dir_all(&runtime);
    }

    // "p/q" leads to the runtime directory, so "p/q/r/s" would be made in "r" and point outside
    #[cfg(unix)]
    #[tokio::test]
    async fn mojang_install_rejects_links_under_links() {
        let url = mojang_server(json!({ "files": {
            "p/q": { "type": "link", "target": ".." },
            "p/q/r/s": { "type": "link", "target": "../../.." }
        } }));
        let runtime = temp_dir("mojang_chain");

        let err = install_from(
            JavaSource::Mojang(&["test-x64"]),
            (&format!("{url}/all.json"), ""),
            &requirement(21),
            &runtime,
            true,
            4,
            &|_| {},
        )
        .await
        .unwrap_err();

        assert!(err.to_string().contains("unsafe path"), "got: {err}");
        assert!(!runtime.join("java-runtime-delta/r").exists());
        let _ = std::fs::remove_dir_all(&runtime);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn mojang_install_replaces_an_old_link_with_the_file() {
        let java_sha1 = hex(&Sha1::new().chain_update(b"java").finalize());
        let url = mojang_server(json!({ "files": {
            JAVA: { "type": "file", "executable": true, "downloads": { "raw":
                { "url": "{url}/java", "sha1": java_sha1, "size": 4 } } }
        } }));
        let runtime = temp_dir("mojang_old_link");
        let java = runtime.join("java-runtime-delta").join(JAVA);
        let target = runtime.join("target");
        std::fs::create_dir_all(java.parent().unwrap()).unwrap();
        // The content is right, but it is the content of the target
        std::fs::write(&target, b"java").unwrap();
        std::os::unix::fs::symlink(&target, &java).unwrap();

        install_from(
            JavaSource::Mojang(&["test-x64"]),
            (&format!("{url}/all.json"), ""),
            &requirement(21),
            &runtime,
            true,
            4,
            &|_| {},
        )
        .await
        .unwrap();

        assert!(!java.is_symlink());
        assert_eq!(std::fs::read(&java).unwrap(), b"java");
        assert!(target.is_file());
        let _ = std::fs::remove_dir_all(&runtime);
    }

    fn tar_gz(files: &[(&str, &[u8])]) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut builder = tar::Builder::new(gz);
        for (path, data) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder.append_data(&mut header, path, *data).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    fn temurin_server(archive: Vec<u8>, checksum: String) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let releases = json!([{
            "release_name": "jdk-17.0.1+1",
            "binary": { "package": { "link": format!("{url}/jre.tar.gz"), "checksum": checksum } }
        }]);
        // Only Java 17 is served: asking for 16 must ask for 17
        serve(
            listener,
            vec![
                (
                    "/api/17/hotspot?os=linux&architecture=aarch64&image_type=jre".to_string(),
                    releases.to_string().into_bytes(),
                ),
                ("/jre.tar.gz".to_string(), archive),
            ],
        );
        url
    }

    #[tokio::test]
    async fn temurin_install_extracts_without_the_top_directory() {
        let java_path = format!("jdk-17.0.1+1-jre/{JAVA}");
        let archive = tar_gz(&[(&java_path, b"java"), ("jdk-17.0.1+1-jre/release", b"17")]);
        let checksum = hex(&Sha256::digest(&archive));
        let url = temurin_server(archive, checksum);
        let runtime = temp_dir("temurin");

        let java = install_from(
            JavaSource::Temurin {
                os: "linux",
                arch: "aarch64",
            },
            ("", &format!("{url}/api")),
            &requirement(16),
            &runtime,
            true,
            4,
            &|_| {},
        )
        .await
        .unwrap();

        assert_eq!(java, runtime.join("java-runtime-delta").join(JAVA));
        assert!(runtime.join("java-runtime-delta/release").is_file());
        let _ = std::fs::remove_dir_all(&runtime);
    }

    #[tokio::test]
    async fn temurin_install_checks_the_checksum() {
        let archive = tar_gz(&[("jdk/bin/java", b"java")]);
        let url = temurin_server(archive, "00".repeat(32));
        let runtime = temp_dir("temurin_checksum");

        let err = install_from(
            JavaSource::Temurin {
                os: "linux",
                arch: "aarch64",
            },
            ("", &format!("{url}/api")),
            &requirement(17),
            &runtime,
            true,
            4,
            &|_| {},
        )
        .await
        .unwrap_err();

        assert!(err.to_string().contains("SHA-256 mismatch"), "got: {err}");
        assert!(!runtime.join("java-runtime-delta/bin").exists());
        let _ = std::fs::remove_dir_all(&runtime);
    }

    #[tokio::test]
    async fn a_failed_temurin_download_keeps_the_installed_java() {
        let archive = tar_gz(&[("jdk/bin/java", b"new")]);
        let url = temurin_server(archive, "00".repeat(32));
        let runtime = temp_dir("temurin_keep");
        let dir = runtime.join("java-runtime-delta");
        let java = dir.join(JAVA);
        std::fs::create_dir_all(java.parent().unwrap()).unwrap();
        std::fs::write(&java, "old").unwrap();
        std::fs::write(dir.join(".version"), "jdk-17.0.0+1").unwrap();

        let err = install_from(
            JavaSource::Temurin {
                os: "linux",
                arch: "aarch64",
            },
            ("", &format!("{url}/api")),
            &requirement(17),
            &runtime,
            true,
            4,
            &|_| {},
        )
        .await
        .unwrap_err();

        assert!(err.to_string().contains("SHA-256 mismatch"), "got: {err}");
        assert_eq!(
            find_java("java-runtime-delta", &runtime),
            Some(java.clone())
        );
        assert_eq!(std::fs::read(&java).unwrap(), b"old");
        let _ = std::fs::remove_dir_all(&runtime);
    }

    #[tokio::test]
    async fn temurin_install_rejects_links_outside_the_runtime() {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut builder = tar::Builder::new(gz);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        builder
            .append_link(&mut header, "jdk/lib/evil", "../../outside")
            .unwrap();
        let archive = builder.into_inner().unwrap().finish().unwrap();
        let checksum = hex(&Sha256::digest(&archive));
        let url = temurin_server(archive, checksum);
        let runtime = temp_dir("temurin_link");

        let err = install_from(
            JavaSource::Temurin {
                os: "linux",
                arch: "aarch64",
            },
            ("", &format!("{url}/api")),
            &requirement(17),
            &runtime,
            true,
            4,
            &|_| {},
        )
        .await
        .unwrap_err();

        assert!(err.to_string().contains("unsupported link"), "got: {err}");
        assert!(!runtime.join("java-runtime-delta/lib/evil").exists());
        let _ = std::fs::remove_dir_all(&runtime);
    }

    // Every link here looks safe by its text, but "evil" would land two levels above the directory
    #[cfg(unix)]
    #[test]
    fn temurin_archive_cannot_write_under_links() {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut builder = tar::Builder::new(gz);
        for (path, target) in [("jdk/p/q", ".."), ("jdk/p/q/r/s", "../../..")] {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            builder.append_link(&mut header, path, target).unwrap();
        }
        let mut header = tar::Header::new_gnu();
        header.set_size(4);
        header.set_mode(0o644);
        builder
            .append_data(&mut header, "jdk/p/q/r/s/evil", &b"evil"[..])
            .unwrap();
        let archive = builder.into_inner().unwrap().finish().unwrap();
        let root = temp_dir("temurin_chain");
        let dir = root.join("runtime/java-runtime-delta");

        let err = temurin::extract_tar_gz(&archive, &dir).unwrap_err();

        assert!(err.to_string().contains("unsafe path"), "got: {err}");
        assert!(!root.join("evil").exists());
        assert!(!dir.join("r").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
