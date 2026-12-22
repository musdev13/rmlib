use std::path::{Path, PathBuf};

use super::{find_java, list_system_java};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum JavaKind {
    Managed,
    System,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaInstall {
    /// Selector accepted by `resolve_java` and `rml run --java`.
    pub name: String,
    pub kind: JavaKind,
    pub version: String,
    pub executable: PathBuf,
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
            let Some(executable) = find_java(&name, runtime_path) else {
                continue;
            };
            let version = std::fs::read_to_string(entry.path().join("release"))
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
}
