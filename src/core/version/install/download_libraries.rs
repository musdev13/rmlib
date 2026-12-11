use musutils;
use std::path::Path;

use musutils::http::HttpError;

pub async fn download_libraries(
    version_json: &serde_json::Value,
    libs_path: &Path,
    line: &str,
    alibs: usize,
    soft: bool,
) -> Result<(), Vec<HttpError>> {
    download_libraries_reporting(version_json, libs_path, line, alibs, soft, &|_, _, _| {}).await
}

pub(crate) async fn download_libraries_reporting(
    version_json: &serde_json::Value,
    libs_path: &Path,
    line: &str,
    alibs: usize,
    soft: bool,
    on_progress: &(dyn Fn(usize, usize, usize) + Send + Sync),
) -> Result<(), Vec<HttpError>> {
    println!(
        "{}: downloading libraries...",
        musutils::types::Status::Task.as_colored_str()
    );

    let mut libs_downloader = musutils::http::async_downloader::AsyncDownloader::new(
        alibs,
        musutils::http::async_downloader::HashAlgo::Sha1,
    );

    let my_os = match musutils::os::get_os() {
        musutils::os::OS::Windows => "windows",
        musutils::os::OS::Linux => "linux",
        musutils::os::OS::MacOs => "osx",
        musutils::os::OS::Unknown => "unknown",
    };

    let my_arch = musutils::os::get_arch();

    let my_arch_str = match my_arch {
        musutils::os::Arch::X64 => "64",
        musutils::os::Arch::X86 => "32",
        musutils::os::Arch::Arm64 => "arm64",
        musutils::os::Arch::Arm => "arm32",
        musutils::os::Arch::Unknown => "unknown",
    };

    let (os_native_key, arch_native_key) = match musutils::os::get_os() {
        musutils::os::OS::Windows => match my_arch {
            musutils::os::Arch::Arm64 => ("natives-windows", Some("arm64")),
            musutils::os::Arch::X86 => ("natives-windows", Some("x86")),
            _ => ("natives-windows", None),
        },
        musutils::os::OS::Linux => match my_arch {
            musutils::os::Arch::Arm64 => ("natives-linux", Some("arm64")),
            _ => ("natives-linux", None),
        },
        musutils::os::OS::MacOs => match my_arch {
            musutils::os::Arch::Arm64 => ("natives-macos", Some("arm64")),
            _ => ("natives-macos", None),
        },
        _ => ("unknown", None),
    };

    if let Some(libraries) = version_json.get("libraries").and_then(|l| l.as_array()) {
        for library in libraries {
            let mut is_allowed = true;

            if let Some(rules) = library.get("rules").and_then(|r| r.as_array()) {
                is_allowed = false;

                for rule in rules {
                    let action = rule
                        .get("action")
                        .and_then(|a| a.as_str())
                        .unwrap_or("allow");
                    let is_allow_action = action == "allow";

                    if let Some(os_filter) = rule.get("os") {
                        if let Some(os_name) = os_filter.get("name").and_then(|n| n.as_str())
                            && os_name == my_os
                        {
                            is_allowed = is_allow_action;
                        }
                    } else {
                        is_allowed = is_allow_action;
                    }
                }
            }

            if !is_allowed {
                continue;
            }

            let name = library.get("name").and_then(|n| n.as_str()).unwrap_or("");
            if name.is_empty() {
                continue;
            }

            if name.contains(":natives-") {
                if !name.contains(os_native_key) {
                    continue;
                }
                if let Some(arch_key) = arch_native_key {
                    if !name.contains(arch_key) {
                        continue;
                    }
                } else {
                    if name.contains("arm64")
                        || name.contains("x86")
                        || name.contains("amd64")
                        || name.contains("-32")
                    {
                        continue;
                    }
                }
            }

            let mut final_url = String::new();
            let mut final_path = String::new();
            let mut final_sha1: Option<String> = None;

            if let Some(downloads) = library.get("downloads") {
                let native_classifier = library
                    .get("natives")
                    .and_then(|n| n.get(my_os))
                    .and_then(|c| c.as_str())
                    .map(|c| c.replace("${arch}", my_arch_str));

                if let Some(ref classifier) = native_classifier {
                    if let Some(classifier_obj) =
                        downloads.get("classifiers").and_then(|c| c.get(classifier))
                    {
                        final_url = classifier_obj
                            .get("url")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        final_path = classifier_obj
                            .get("path")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        final_sha1 = classifier_obj
                            .get("sha1")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                    }
                } else if let Some(artifact) = downloads.get("artifact") {
                    final_url = artifact
                        .get("url")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    final_path = artifact
                        .get("path")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    final_sha1 = artifact
                        .get("sha1")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                }
            } else {
                let mut ancient_classifier: Option<String> = None;

                if let Some(natives_obj) = library.get("natives") {
                    if let Some(cls) = natives_obj.get(my_os).and_then(|c| c.as_str()) {
                        ancient_classifier = Some(cls.replace("${arch}", my_arch_str));
                    } else {
                        continue;
                    }
                }

                if let Some(maven_path) =
                    crate::core::types::build_maven_path(name, ancient_classifier.as_deref())
                {
                    final_path = maven_path.clone();
                    let base_url = library
                        .get("url")
                        .and_then(|u| u.as_str())
                        .unwrap_or("https://libraries.minecraft.net/");
                    final_url = format!("{}{}", base_url, maven_path);
                    final_sha1 = None;
                }
            }

            if final_url.is_empty() || final_path.is_empty() {
                continue;
            }

            let lib_path = libs_path.join(&final_path);

            if soft && lib_path.exists() {
                continue;
            }

            libs_downloader.push(final_url, lib_path, final_sha1, None, None);
        }
    }

    println!(
        "{}: waiting downloading tasks",
        musutils::types::Status::Task.as_colored_str()
    );
    let join_result = libs_downloader.join_with_progress(on_progress).await;
    println!("{}", line);
    match join_result {
        Ok(()) => {
            println!(
                "{}: libs downloaded",
                musutils::types::Status::Ok.as_colored_str()
            );
            Ok(())
        }
        Err(errors) => {
            eprintln!(
                "{}: libs download finished with {} error(s)",
                musutils::types::Status::Err.as_colored_str(),
                errors.len()
            );
            for (i, e) in errors.iter().take(10).enumerate() {
                eprintln!("  {}. {}", i + 1, e);
            }
            if errors.len() > 10 {
                eprintln!("  ... and {} more", errors.len() - 10);
            }
            Err(errors)
        }
    }
}
