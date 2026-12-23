use std::path::{Path, PathBuf};

use super::install_java::install_java_with_provider;
use super::java_source::JavaProvider;
use super::runtime_dir::{component_dir, remove_abandoned_parts};
use super::{find_java, install_java, list_system_java, mojang};
use crate::core::version::ErrorType;
use crate::core::version::install::InstallEvent;
use std::io;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JavaKind {
    Managed,
    System,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct JavaInstall {
    /// Selector accepted by `resolve_java` and `rml run --java`.
    pub name: String,
    pub kind: JavaKind,
    pub version: String,
    pub executable: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct JavaVerification {
    pub name: String,
    pub missing: Vec<PathBuf>,
    pub corrupt: Vec<PathBuf>,
    pub repaired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct JavaInstallResult {
    pub executable: PathBuf,
    pub already_installed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct JavaVersionInstallResult {
    pub game_java_component: String,
    pub component: String,
    pub major: u32,
    pub provider: JavaProvider,
    pub executable: PathBuf,
    pub already_installed: bool,
}

/// Return the standard Mojang runtime component for supported Minecraft Java majors.
pub fn component_for_major(major: u32) -> Option<&'static str> {
    match major {
        8 => Some("jre-legacy"),
        16 => Some("java-runtime-alpha"),
        17 => Some("java-runtime-gamma"),
        21 => Some("java-runtime-delta"),
        25 => Some("java-runtime-epsilon"),
        _ => None,
    }
}

/// Install a runtime, skipping network work when its local files pass verification.
pub async fn install_java_runtime<F>(
    component: &str,
    major: u32,
    runtime_path: &Path,
    on_event: F,
) -> Result<JavaInstallResult, ErrorType>
where
    F: Fn(InstallEvent) + Send + Sync,
{
    let current = verify_java(component, runtime_path, false, Some(major), |_| {}).await?;
    if current.missing.is_empty() && current.corrupt.is_empty() {
        check_major(component, major, runtime_path)?;
        remove_abandoned_parts(&runtime_path.join(component));
        let executable = find_java(component, runtime_path).ok_or_else(|| {
            ErrorType::Java(format!(
                "no Java executable in {}",
                runtime_path.join(component).display()
            ))
        })?;
        return Ok(JavaInstallResult {
            executable,
            already_installed: true,
        });
    }
    let executable = install_java(
        &super::JavaRequirement {
            component: component.to_owned(),
            major,
        },
        runtime_path,
        false,
        16,
        on_event,
    )
    .await?;
    check_major(component, major, runtime_path)?;
    Ok(JavaInstallResult {
        executable,
        already_installed: false,
    })
}

/// Install a runtime using Mojang's build or an OpenJDK build from Eclipse Adoptium.
pub async fn install_java_runtime_with_provider<F>(
    component: &str,
    major: u32,
    provider: JavaProvider,
    runtime_path: &Path,
    on_event: F,
) -> Result<JavaInstallResult, ErrorType>
where
    F: Fn(InstallEvent) + Send + Sync,
{
    if provider == JavaProvider::Mojang {
        return install_java_runtime(component, major, runtime_path, on_event).await;
    }
    let current = verify_java(component, runtime_path, false, Some(major), |_| {}).await?;
    if current.missing.is_empty() && current.corrupt.is_empty() {
        check_major(component, major, runtime_path)?;
        let executable = find_java(component, runtime_path).ok_or_else(|| {
            ErrorType::Java(format!(
                "no Java executable in {}",
                runtime_path.join(component).display()
            ))
        })?;
        return Ok(JavaInstallResult {
            executable,
            already_installed: true,
        });
    }
    let executable = install_java_with_provider(
        provider,
        &super::JavaRequirement {
            component: component.to_owned(),
            major,
        },
        runtime_path,
        false,
        16,
        on_event,
    )
    .await?;
    check_major(component, major, runtime_path)?;
    Ok(JavaInstallResult {
        executable,
        already_installed: false,
    })
}

fn check_major(component: &str, major: u32, runtime_path: &Path) -> Result<(), ErrorType> {
    let release = release_path(&runtime_path.join(component));
    let installed = std::fs::read_to_string(release)
        .ok()
        .and_then(|content| runtime_major(&content));
    match installed {
        // Temurin has no Java 16
        Some(17) if major == 16 => Ok(()),
        Some(installed) if installed != major => Err(ErrorType::Java(format!(
            "{component} is Java {installed}, not Java {major}"
        ))),
        _ => Ok(()),
    }
}

/// Install the Java runtime required by a Minecraft version JSON document.
pub async fn install_java_for_version<F>(
    version_json: &serde_json::Value,
    provider: JavaProvider,
    runtime_path: &Path,
    on_event: F,
) -> Result<JavaVersionInstallResult, ErrorType>
where
    F: Fn(InstallEvent) + Send + Sync,
{
    let (requirement, component) = java_target(version_json, provider)?;
    let result = install_java_runtime_with_provider(
        &component,
        requirement.major,
        provider,
        runtime_path,
        on_event,
    )
    .await?;
    Ok(JavaVersionInstallResult {
        game_java_component: requirement.component,
        component,
        major: requirement.major,
        provider,
        executable: result.executable,
        already_installed: result.already_installed,
    })
}

fn java_target(
    version_json: &serde_json::Value,
    provider: JavaProvider,
) -> Result<(super::JavaRequirement, String), ErrorType> {
    if !version_json.is_object() {
        return Err(ErrorType::InvalidData(
            "Minecraft version JSON must be an object".into(),
        ));
    }
    let requirement = super::required_java(version_json);
    let component = match provider {
        JavaProvider::Mojang => requirement.component.clone(),
        JavaProvider::Adoptium => format!("adoptium-java-{}", requirement.major),
        JavaProvider::OpenJdk => format!("openjdk-{}", requirement.major),
    };
    Ok((requirement, component))
}

/// List Java runtimes managed by rml and system Java installations.
pub fn available_java(runtime_path: &Path) -> Vec<JavaInstall> {
    let mut found = Vec::new();
    if let Ok(entries) = std::fs::read_dir(runtime_path) {
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !entry.path().join(".version").is_file() {
                continue;
            }
            let executable = find_java(&name, runtime_path).unwrap_or_else(|| {
                entry.path().join(if cfg!(windows) {
                    "bin/java.exe"
                } else {
                    "bin/java"
                })
            });
            let version = std::fs::read_to_string(release_path(&entry.path()))
                .ok()
                .and_then(|release| {
                    release.lines().find_map(|line| {
                        Some(
                            line.strip_prefix("JAVA_VERSION=")?
                                .trim()
                                .trim_matches('"')
                                .to_owned(),
                        )
                    })
                })
                .or_else(|| std::fs::read_to_string(entry.path().join(".version")).ok())
                .unwrap_or_else(|| "unknown".into());
            found.push(JavaInstall {
                name,
                kind: JavaKind::Managed,
                version,
                executable,
            });
        }
    }
    for system in list_system_java() {
        found.push(JavaInstall {
            name: system.name,
            kind: JavaKind::System,
            version: system.version,
            executable: system.executable,
        });
    }
    found.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    found
}

/// Resolve an installed selector or keep a user-provided executable path/command.
pub fn resolve_java(selection: &str, runtime_path: &Path) -> Result<PathBuf, String> {
    if let Some(java) = available_java(runtime_path)
        .into_iter()
        .find(|java| java.name == selection)
    {
        return Ok(java.executable);
    }
    let path = Path::new(selection);
    if path.components().count() > 1 || path.is_absolute() || command_is_on_path(selection) {
        return Ok(path.to_path_buf());
    }
    Err(format!(
        "Java runtime '{selection}' is not installed; run `rml java list` to see available runtimes"
    ))
}

/// Remove a runtime installed into the rml runtime directory. System Java is never removable.
pub fn remove_java(name: &str, runtime_path: &Path) -> Result<(), String> {
    if list_system_java().iter().any(|java| java.name == name) {
        return Err(format!(
            "{name} is a system Java and cannot be removed by rml"
        ));
    }
    let dir = component_dir(runtime_path, name)
        .ok_or_else(|| format!("invalid Java runtime name: {name}"))?;
    if name != "jre-legacy"
        && !name.starts_with("java-runtime-")
        && !name.starts_with("adoptium-java-")
        && !name.starts_with("openjdk-")
    {
        return Err(format!("{name} is not a removable rml Java runtime"));
    }
    let metadata = std::fs::symlink_metadata(&dir)
        .map_err(|error| format!("cannot inspect {}: {error}", dir.display()))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(format!(
            "refusing to remove non-directory runtime {}",
            dir.display()
        ));
    }
    std::fs::remove_dir_all(&dir)
        .map_err(|error| format!("cannot remove {}: {error}", dir.display()))
}

/// Remove an rml-managed runtime by selector or exact installed version.
pub fn remove_java_runtime(
    name: Option<&str>,
    version: Option<&str>,
    runtime_path: &Path,
) -> Result<JavaInstall, String> {
    if name.is_none() && version.is_none() {
        return Err("provide a runtime name or --version".into());
    }
    if let Some(name) = name
        && list_system_java().iter().any(|java| java.name == name)
    {
        return Err(format!(
            "{name} is a system Java and cannot be removed by rml"
        ));
    }
    let managed = available_java(runtime_path)
        .into_iter()
        .filter(|java| java.kind == JavaKind::Managed)
        .collect::<Vec<_>>();
    let selected = if let Some(name) = name {
        let runtime = managed
            .iter()
            .find(|runtime| runtime.name == name)
            .cloned()
            .or_else(|| {
                version.is_none().then(|| JavaInstall {
                    name: name.to_owned(),
                    kind: JavaKind::Managed,
                    version: "unknown".into(),
                    executable: runtime_path.join(name).join(if cfg!(windows) {
                        "bin/java.exe"
                    } else {
                        "bin/java"
                    }),
                })
            })
            .ok_or_else(|| format!("rml-managed Java runtime {name} was not found"))?;
        if let Some(version) = version
            && runtime.version != version
        {
            return Err(format!(
                "{name} has version {}, not {version}",
                runtime.version
            ));
        }
        runtime
    } else {
        let mut matches = managed
            .into_iter()
            .filter(|runtime| runtime.version == version.unwrap_or_default());
        let runtime = matches.next().ok_or_else(|| {
            format!(
                "no rml-managed Java runtime has version {}",
                version.unwrap_or_default()
            )
        })?;
        if matches.next().is_some() {
            let names = available_java(runtime_path)
                .into_iter()
                .filter(|entry| {
                    entry.kind == JavaKind::Managed && entry.version == version.unwrap_or_default()
                })
                .map(|entry| entry.name)
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "version {} matches multiple runtimes: {names}; specify a runtime name",
                version.unwrap_or_default()
            ));
        }
        runtime
    };
    remove_java(&selected.name, runtime_path)?;
    Ok(selected)
}

/// Check the runtime marker, executable and version metadata; optionally reinstall the runtime.
pub async fn verify_java<F>(
    name: &str,
    runtime_path: &Path,
    repair: bool,
    major: Option<u32>,
    on_event: F,
) -> Result<JavaVerification, ErrorType>
where
    F: Fn(InstallEvent) + Send + Sync,
{
    verify_java_with_provider(
        name,
        runtime_path,
        repair,
        major,
        JavaProvider::Mojang,
        on_event,
    )
    .await
}

pub async fn verify_java_with_provider<F>(
    name: &str,
    runtime_path: &Path,
    repair: bool,
    major: Option<u32>,
    provider: JavaProvider,
    on_event: F,
) -> Result<JavaVerification, ErrorType>
where
    F: Fn(InstallEvent) + Send + Sync,
{
    if let Some(system) = list_system_java()
        .into_iter()
        .find(|java| java.name == name)
    {
        let mut report = JavaVerification {
            name: name.to_owned(),
            missing: Vec::new(),
            corrupt: Vec::new(),
            repaired: false,
        };
        let Some(home) = system.executable.parent().and_then(Path::parent) else {
            return Err(ErrorType::Java(format!(
                "cannot locate system Java home for {name}"
            )));
        };
        if !system.executable.is_file() {
            report.missing.push(system.executable.clone());
        }
        let release = home.join("release");
        if !release.is_file() {
            report.missing.push(release);
        }
        if repair && (!report.missing.is_empty() || !report.corrupt.is_empty()) {
            return Err(ErrorType::Java(format!(
                "cannot repair system Java {name}; repair it with your system package manager"
            )));
        }
        return Ok(report);
    }
    let dir = component_dir(runtime_path, name)
        .ok_or_else(|| ErrorType::InvalidData(format!("invalid Java runtime name: {name}")))?;
    let marker = dir.join(".version");
    let java = find_java(name, runtime_path).unwrap_or_else(|| {
        dir.join(if cfg!(windows) {
            "bin/java.exe"
        } else {
            "bin/java"
        })
    });
    let release = release_path(&dir);
    let mut report = inspect_runtime(name, &dir, &release, &java).await?;
    if !repair || (report.missing.is_empty() && report.corrupt.is_empty()) {
        return Ok(report);
    }
    let major = major
        .or_else(|| runtime_major(&std::fs::read_to_string(&release).ok().unwrap_or_default()))
        .or_else(|| {
            std::fs::read_to_string(&marker)
                .ok()
                .and_then(|v| runtime_major(&v))
        })
        .or_else(|| component_major(name))
        .ok_or_else(|| {
            ErrorType::Java(format!(
                "cannot determine Java major version for {name}; pass --major"
            ))
        })?;
    let req = super::JavaRequirement {
        component: name.to_owned(),
        major,
    };
    if provider == JavaProvider::Mojang {
        install_java(&req, runtime_path, false, 16, &on_event).await?;
    } else {
        install_java_with_provider(provider, &req, runtime_path, false, 16, &on_event).await?;
    }
    let java = find_java(name, runtime_path).unwrap_or(java);
    let release = release_path(&dir);
    report = inspect_runtime(name, &dir, &release, &java).await?;
    report.repaired = true;
    Ok(report)
}

fn release_path(dir: &Path) -> PathBuf {
    [
        dir.join("release"),
        dir.join("jre.bundle/Contents/Home/release"),
        dir.join("Contents/Home/release"),
    ]
    .into_iter()
    .find(|path| path.is_file())
    .unwrap_or_else(|| dir.join("release"))
}

async fn inspect_runtime(
    name: &str,
    dir: &Path,
    release: &Path,
    executable: &Path,
) -> Result<JavaVerification, ErrorType> {
    let owned = (name.to_owned(), dir.to_owned());
    let paths = (release.to_owned(), executable.to_owned());
    tokio::task::spawn_blocking(move || inspect_files(&owned.0, &owned.1, &paths.0, &paths.1))
        .await
        .map_err(|e| ErrorType::Java(format!("checking Java {name} failed: {e}")))
}

fn inspect_files(name: &str, dir: &Path, release: &Path, executable: &Path) -> JavaVerification {
    let marker = &dir.join(".version");
    let mut report = JavaVerification {
        name: name.to_owned(),
        missing: Vec::new(),
        corrupt: Vec::new(),
        repaired: false,
    };
    match std::fs::read_to_string(marker) {
        Ok(version) if !version.trim().is_empty() => {}
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            report.corrupt.push(marker.to_path_buf())
        }
        _ => report.missing.push(marker.to_path_buf()),
    }
    if !executable.is_file() {
        report.missing.push(executable.to_path_buf());
    }
    match std::fs::read_to_string(release) {
        Ok(content) if runtime_major(&content).is_some() => {}
        Ok(_) => report.corrupt.push(release.to_path_buf()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            report.missing.push(release.to_path_buf())
        }
        Err(_) => report.corrupt.push(release.to_path_buf()),
    }
    let (missing, corrupt) = mojang::check_files(dir);
    report.missing.extend(missing);
    report.corrupt.extend(corrupt);
    report.missing.sort();
    report.missing.dedup();
    report.corrupt.sort();
    report.corrupt.dedup();
    report
}

fn runtime_major(text: &str) -> Option<u32> {
    let version = text
        .lines()
        .find_map(|line| line.strip_prefix("JAVA_VERSION="))
        .map(|v| v.trim().trim_matches('"'))
        .unwrap_or(text.trim());
    let numbers = version
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|part| part.parse::<u32>().ok())
        .collect::<Vec<_>>();
    match numbers.as_slice() {
        [1, minor, ..] => Some(*minor),
        [major, ..] => Some(*major),
        [] => None,
    }
}

pub(crate) fn component_major(component: &str) -> Option<u32> {
    component
        .strip_prefix("adoptium-java-")
        .or_else(|| component.strip_prefix("openjdk-"))
        .and_then(|value| value.parse().ok())
        .or_else(|| {
            [8, 16, 17, 21, 25]
                .into_iter()
                .find(|major| component_for_major(*major) == Some(component))
                .or_else(|| {
                    let old = ["java-runtime-beta", "java-runtime-gamma-snapshot"];
                    old.contains(&component).then_some(17)
                })
        })
}

fn command_is_on_path(command: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| command_in_paths(command, &path))
}

fn command_in_paths(command: &str, paths: &std::ffi::OsStr) -> bool {
    std::env::split_paths(paths).any(|dir| {
        let executable = dir.join(command);
        executable.is_file() || (cfg!(windows) && executable.with_extension("exe").is_file())
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn game_version_metadata_selects_its_java_component_and_major() {
        let metadata = serde_json::json!({
            "id": "b1.7.3",
            "javaVersion": { "component": "jre-legacy", "majorVersion": 8 }
        });
        let (required, mojang) =
            super::java_target(&metadata, super::JavaProvider::Mojang).unwrap();
        assert_eq!(required.component, "jre-legacy");
        assert_eq!(required.major, 8);
        assert_eq!(mojang, "jre-legacy");
        let (_, openjdk) = super::java_target(&metadata, super::JavaProvider::OpenJdk).unwrap();
        assert_eq!(openjdk, "openjdk-8");
        assert!(super::java_target(&serde_json::json!(null), super::JavaProvider::Mojang).is_err());
    }

    use super::*;

    #[test]
    fn lists_managed_runtime_by_component_name_and_resolves_it() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path().join("java-runtime-gamma");
        let java_exe = if cfg!(windows) { "java.exe" } else { "java" };
        std::fs::create_dir_all(runtime.join("bin")).unwrap();
        std::fs::write(runtime.join("bin").join(java_exe), b"java").unwrap();
        std::fs::write(runtime.join(".version"), "21.0.1").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = std::fs::metadata(runtime.join("bin").join(java_exe))
                .unwrap()
                .permissions();
            permissions.set_mode(0o755);
            std::fs::set_permissions(runtime.join("bin").join(java_exe), permissions).unwrap();
        }

        let found = available_java(temp.path());
        let managed = found
            .iter()
            .find(|java| java.name == "java-runtime-gamma")
            .unwrap();
        assert_eq!(managed.version, "21.0.1");
        assert_eq!(
            resolve_java("java-runtime-gamma", temp.path()).unwrap(),
            runtime.join("bin").join(java_exe)
        );
    }

    #[test]
    fn keeps_explicit_paths_and_rejects_unknown_names() {
        let temp = tempfile::tempdir().unwrap();
        assert_eq!(
            resolve_java("/opt/jdk/bin/java", temp.path()).unwrap(),
            PathBuf::from("/opt/jdk/bin/java")
        );
        assert!(
            resolve_java("missing-runtime", temp.path())
                .unwrap_err()
                .contains("rml java list")
        );
    }

    #[test]
    fn accepts_commands_found_on_path() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("custom-java"), b"java").unwrap();
        let result = std::env::join_paths([temp.path()]).unwrap();
        assert!(command_in_paths("custom-java", &result));
        assert!(!command_in_paths("missing-java", &result));
    }

    #[test]
    fn remove_java_only_removes_managed_runtime_directory() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path().join("java-runtime-gamma");
        std::fs::create_dir_all(runtime.join("bin")).unwrap();
        std::fs::write(runtime.join(".version"), "21.0.1").unwrap();
        std::fs::write(runtime.join("bin/java"), b"java").unwrap();

        remove_java("java-runtime-gamma", temp.path()).unwrap();
        assert!(!runtime.exists());
        assert!(remove_java("another-managed-looking-dir", temp.path()).is_err());
    }

    #[tokio::test]
    async fn verify_java_reports_missing_runtime_parts() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path().join("java-runtime-gamma");
        let java_exe = if cfg!(windows) { "java.exe" } else { "java" };
        std::fs::create_dir_all(runtime.join("bin")).unwrap();
        std::fs::write(runtime.join(".version"), "21.0.1").unwrap();

        let report = verify_java("java-runtime-gamma", temp.path(), false, None, |_| {})
            .await
            .unwrap();
        assert_eq!(
            report.missing,
            [runtime.join("bin").join(java_exe), runtime.join("release")]
        );
        assert!(!report.repaired);
    }

    #[tokio::test]
    async fn verify_java_finds_a_changed_file() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path().join("java-runtime-delta");
        let java_exe = if cfg!(windows) { "java.exe" } else { "java" };
        std::fs::create_dir_all(runtime.join("bin")).unwrap();
        std::fs::write(runtime.join(".version"), "21.0.1").unwrap();
        std::fs::write(runtime.join("release"), "JAVA_VERSION=\"21.0.1\"\n").unwrap();
        std::fs::write(runtime.join("bin").join(java_exe), b"stub").unwrap();
        let manifest = serde_json::json!({ "files": { format!("bin/{java_exe}"): {
            "type": "file",
            "downloads": { "raw": { "url": "http://127.0.0.1", "size": 4,
                "sha1": "23524be9dba14bc2f1975b37f95c3381771595c8" } }
        } } });
        std::fs::write(runtime.join(".manifest.json"), manifest.to_string()).unwrap();
        let verify = async || {
            verify_java("java-runtime-delta", temp.path(), false, None, |_| {})
                .await
                .unwrap()
        };

        let report = verify().await;
        assert_eq!(report.corrupt, [runtime.join("bin").join(java_exe)]);
        assert!(report.missing.is_empty());

        std::fs::write(runtime.join("bin").join(java_exe), b"java").unwrap();
        assert!(verify().await.corrupt.is_empty());

        std::fs::write(runtime.join(".manifest.json"), "{").unwrap();
        assert_eq!(verify().await.corrupt, [runtime.join(".manifest.json")]);
    }

    #[test]
    fn majors_and_components_match_mojang() {
        for (major, component) in [
            (8, "jre-legacy"),
            (16, "java-runtime-alpha"),
            (17, "java-runtime-gamma"),
            (21, "java-runtime-delta"),
            (25, "java-runtime-epsilon"),
        ] {
            assert_eq!(component_for_major(major), Some(component));
            assert_eq!(component_major(component), Some(major));
        }
        assert_eq!(component_major("java-runtime-beta"), Some(17));
        assert_eq!(component_major("java-runtime-gamma-snapshot"), Some(17));
        assert_eq!(component_for_major(11), None);
    }

    #[tokio::test]
    async fn install_java_runtime_rejects_a_component_of_another_major() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path().join("java-runtime-gamma");
        let java_exe = if cfg!(windows) { "java.exe" } else { "java" };
        std::fs::create_dir_all(runtime.join("bin")).unwrap();
        std::fs::write(runtime.join(".version"), "17.0.8").unwrap();
        std::fs::write(runtime.join("release"), "JAVA_VERSION=\"17.0.8\"\n").unwrap();
        std::fs::write(runtime.join("bin").join(java_exe), b"java").unwrap();

        let error = install_java_runtime("java-runtime-gamma", 21, temp.path(), |_| {})
            .await
            .unwrap_err();
        assert!(error.to_string().contains("is Java 17, not Java 21"));
        assert!(check_major("java-runtime-gamma", 16, temp.path()).is_ok());
    }

    #[tokio::test]
    async fn install_java_runtime_skips_download_when_healthy() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path().join("java-runtime-gamma");
        let java_exe = if cfg!(windows) { "java.exe" } else { "java" };
        std::fs::create_dir_all(runtime.join("bin")).unwrap();
        std::fs::write(runtime.join(".version"), "21.0.1").unwrap();
        std::fs::write(runtime.join("release"), "JAVA_VERSION=\"21.0.1\"\n").unwrap();
        std::fs::write(runtime.join("bin").join(java_exe), b"java").unwrap();

        let result = install_java_runtime("java-runtime-gamma", 21, temp.path(), |_| {})
            .await
            .unwrap();
        assert!(result.already_installed);
        assert_eq!(result.executable, runtime.join("bin").join(java_exe));
    }
}
