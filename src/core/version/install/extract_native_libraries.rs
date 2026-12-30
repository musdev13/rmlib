use musutils;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::core::terminal::printable;

pub fn extract_native_libraries(libs_path: &Path) {
    let natives_target_path = libs_path.join("natives");
    fs::create_dir_all(&natives_target_path).ok();

    println!(
        "{}: extracting native libraries to {}...",
        musutils::types::Status::Task.as_colored_str(),
        printable(natives_target_path.display())
    );

    let target_ext = match musutils::os::get_os() {
        musutils::os::OS::Windows => ".dll",
        musutils::os::OS::Linux => ".so",
        musutils::os::OS::MacOs => ".dylib",
        _ => "",
    };

    fn scan_dir(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
        if dir.is_dir() {
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.is_dir() {
                    scan_dir(&path, files)?;
                } else if path.extension().and_then(|s| s.to_str()) == Some("jar") {
                    files.push(path);
                }
            }
        }
        Ok(())
    }

    let mut jar_files = Vec::new();
    let _ = scan_dir(libs_path, &mut jar_files);

    for jar_path in jar_files {
        if let Ok(file) = fs::File::open(&jar_path)
            && let Ok(mut archive) = zip::ZipArchive::new(file)
        {
            let mut contains_native_ext = false;
            if !target_ext.is_empty() {
                for i in 0..archive.len() {
                    if let Ok(file) = archive.by_index(i)
                        && file
                            .name()
                            .map(|n| n.ends_with(target_ext))
                            .unwrap_or(false)
                    {
                        contains_native_ext = true;
                        break;
                    }
                }
            }

            if !contains_native_ext {
                continue;
            }

            for i in 0..archive.len() {
                if let Ok(mut file) = archive.by_index(i) {
                    let name = match file.name() {
                        Ok(n) => n.to_string(),
                        Err(_) => continue,
                    };

                    if name.contains("META-INF") || file.is_dir() {
                        continue;
                    }

                    if !target_ext.is_empty()
                        && name.ends_with(target_ext)
                        && let Some(file_name) = Path::new(&name).file_name()
                    {
                        let out_path = natives_target_path.join(file_name);

                        if let Ok(mut out_file) = fs::File::create(&out_path) {
                            io::copy(&mut file, &mut out_file).ok();
                        }
                    }
                }
            }
        }
    }

    println!(
        "{}: natives extracted successfully!",
        musutils::types::Status::Ok.as_colored_str()
    );
}

pub fn extract_version_natives(json: &serde_json::Value, libs: &Path, id: &str) -> io::Result<()> {
    if !crate::core::safe_name(id) {
        return Err(io::Error::other("invalid version id"));
    }
    let target = libs.join("natives").join(id);
    fs::create_dir_all(&target)?;
    let ctx = super::download_libraries::context();
    for item in crate::core::run::verify_libraries::artifacts(json, &ctx)?
        .into_iter()
        .filter(|a| a.native)
    {
        let mut archive = zip::ZipArchive::new(fs::File::open(libs.join(item.path))?)?;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            let name = entry.name().map_err(io::Error::other)?;
            if entry.is_dir()
                || name.starts_with("META-INF/")
                || item.excludes.iter().any(|p| name.starts_with(p))
            {
                continue;
            }
            if !crate::core::safe_relative(&name) {
                return Err(io::Error::other("unsafe archive entry"));
            }
            let filename = name.rsplit('/').next().unwrap_or_default();
            let matches = match ctx.my_os.as_str() {
                "linux" => filename.ends_with(".so") || filename.contains(".so."),
                "windows" => filename.ends_with(".dll"),
                "osx" => filename.ends_with(".dylib") || filename.ends_with(".jnilib"),
                _ => false,
            };
            if matches {
                let dst = target.join(filename);
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(&mut entry, &mut bytes)?;
                musutils::fs::write_atomic(dst, bytes)?;
            }
        }
    }
    Ok(())
}
