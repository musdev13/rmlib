use std::path::{Path, PathBuf};

use musutils::os::{Arch, OS};

const JAVA_EXE: &str = if cfg!(windows) { "java.exe" } else { "java" };

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemJava {
    pub name: String,
    pub version: String,
    pub arch: Option<String>,
    pub executable: PathBuf,
}

// Java is never run: its version and architecture come from the release file of the JDK or JRE
pub fn find_system_java(major: u32) -> Option<PathBuf> {
    let os = musutils::os::get_os();
    let (major, arch) = wanted_java(os, musutils::os::get_arch(), major)?;
    pick_java(&candidate_homes(os), major, arch)
}

/// Enumerate system JDK/JRE installations found through JAVA_HOME, PATH and common roots.
pub fn list_system_java() -> Vec<SystemJava> {
    let os = musutils::os::get_os();
    let mut homes = candidate_homes(os)
        .into_iter()
        .map(|home| real_path(&home).unwrap_or(home))
        .collect::<Vec<_>>();
    homes.sort();
    homes.dedup();

    let mut found = homes
        .into_iter()
        .filter_map(|home| {
            let release = std::fs::read_to_string(home.join("release")).ok()?;
            let value = |key: &str| {
                release.lines().find_map(|line| {
                    let v = line.strip_prefix(key)?.strip_prefix('=')?;
                    Some(v.trim().trim_matches('"'))
                })
            };
            let version = value("JAVA_VERSION")?.to_owned();
            let major = major_of(&version_numbers(&version))?;
            let executable = home.join("bin").join(JAVA_EXE);
            if !executable.is_file() {
                return None;
            }
            Some((
                major,
                home,
                version,
                value("OS_ARCH").and_then(arch_of).map(str::to_owned),
                executable,
            ))
        })
        .collect::<Vec<_>>();
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));

    let mut counts = std::collections::HashMap::<u32, usize>::new();
    let mut totals = std::collections::HashMap::<u32, usize>::new();
    for (major, ..) in &found {
        *totals.entry(*major).or_default() += 1;
    }
    found
        .into_iter()
        .map(|(major, _home, version, arch, executable)| {
            let count = counts.entry(major).or_default();
            *count += 1;
            let name = if totals[&major] == 1 {
                format!("system-java-{major}")
            } else {
                format!("system-java-{major}-{}", *count)
            };
            SystemJava {
                name,
                version,
                arch,
                executable,
            }
        })
        .collect()
}

// The same Java that install_java would download
fn wanted_java(os: OS, arch: Arch, major: u32) -> Option<(u32, &'static str)> {
    match (os, arch) {
        (OS::Windows | OS::Linux | OS::MacOs, Arch::X64) => Some((major, "x64")),
        (OS::Windows | OS::Linux, Arch::X86) => Some((major, "x86")),
        // Old versions ship only x64 natives
        (OS::Windows | OS::MacOs, Arch::Arm64) if matches!(major, 8 | 16) => Some((major, "x64")),
        (OS::Windows | OS::MacOs, Arch::Arm64) => Some((major, "arm64")),
        // Temurin has no Java 16
        (OS::Linux, Arch::Arm64) => Some((if major == 16 { 17 } else { major }, "arm64")),
        _ => None,
    }
}

fn candidate_homes(os: OS) -> Vec<PathBuf> {
    let mut homes = Vec::new();
    if let Some(home) = std::env::var_os("JAVA_HOME").filter(|h| !h.is_empty()) {
        homes.push(PathBuf::from(home));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let java = dir.join(JAVA_EXE);
            if !java.is_file() {
                continue;
            }
            homes.extend(home_of(&java));
            // /usr/bin/java and the like are links into the real JDK
            if let Ok(real) = real_path(&java) {
                homes.extend(home_of(&real));
            }
        }
    }
    for root in install_roots(os) {
        homes.extend(subdirs(&root).flat_map(|d| [d.join("Contents/Home"), d]));
    }
    // The official launcher keeps runtime/<component>/<platform>/<component>
    for component in subdirs(&minecraft_dir(os).join("runtime")) {
        for platform in subdirs(&component) {
            let home = platform.join(component.file_name().unwrap_or_default());
            homes.push(home.join("jre.bundle/Contents/Home"));
            homes.push(home);
        }
    }
    homes
}

fn install_roots(os: OS) -> Vec<PathBuf> {
    let mut roots = vec![musutils::fs::expand("~/.jdks")];
    match os {
        OS::Windows => {
            for var in ["ProgramFiles", "ProgramFiles(x86)"] {
                if let Some(dir) = std::env::var_os(var) {
                    let dir = PathBuf::from(dir);
                    for vendor in ["Java", "Eclipse Adoptium", "Microsoft", "Zulu"] {
                        roots.push(dir.join(vendor));
                    }
                }
            }
        }
        OS::Linux => roots.push(PathBuf::from("/usr/lib/jvm")),
        OS::MacOs => {
            roots.push(PathBuf::from("/Library/Java/JavaVirtualMachines"));
            roots.push(musutils::fs::expand("~/Library/Java/JavaVirtualMachines"));
        }
        OS::Unknown => {}
    }
    roots
}

fn minecraft_dir(os: OS) -> PathBuf {
    match os {
        OS::Windows => std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join(".minecraft"),
        OS::MacOs => musutils::fs::expand("~/Library/Application Support/minecraft"),
        _ => musutils::fs::expand("~/.minecraft"),
    }
}

// java.exe does not start from a `\\?\` path
fn real_path(path: &Path) -> std::io::Result<PathBuf> {
    let real = path.canonicalize()?;
    if cfg!(windows)
        && let Some(plain) = real.to_str().and_then(|p| p.strip_prefix(r"\\?\"))
    {
        return Ok(match plain.strip_prefix(r"UNC\") {
            Some(share) => PathBuf::from(format!(r"\\{share}")),
            None => PathBuf::from(plain),
        });
    }
    Ok(real)
}

fn home_of(java: &Path) -> Option<PathBuf> {
    Some(java.parent()?.parent()?.to_path_buf())
}

fn subdirs(dir: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
}

// The newest build of this major and architecture wins
pub(crate) fn pick_java(homes: &[PathBuf], major: u32, arch: &str) -> Option<PathBuf> {
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for home in homes {
        let Ok(release) = std::fs::read_to_string(home.join("release")) else {
            continue;
        };
        let value = |key: &str| {
            release.lines().find_map(|line| {
                let v = line.strip_prefix(key)?.strip_prefix('=')?;
                Some(v.trim().trim_matches('"'))
            })
        };
        let version = version_numbers(value("JAVA_VERSION").unwrap_or_default());
        let java = home.join("bin").join(JAVA_EXE);
        let early_access = value("JAVA_RUNTIME_VERSION").is_some_and(|v| v.contains("-ea"));
        if major_of(&version) != Some(major)
            || value("OS_ARCH").and_then(arch_of) != Some(arch)
            || early_access
            || !java.is_file()
        {
            continue;
        }
        if best.as_ref().is_none_or(|(v, _)| version > *v) {
            best = Some((version, java));
        }
    }
    best.map(|(_, java)| java)
}

fn version_numbers(version: &str) -> Vec<u32> {
    version
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|p| p.parse().ok())
        .collect()
}

// Java 8 and older call themselves 1.8
fn major_of(version: &[u32]) -> Option<u32> {
    match version {
        [1, minor, ..] => Some(*minor),
        [major, ..] => Some(*major),
        [] => None,
    }
}

fn arch_of(os_arch: &str) -> Option<&'static str> {
    match os_arch {
        "x86_64" | "amd64" => Some("x64"),
        "aarch64" | "arm64" => Some("arm64"),
        "x86" | "i386" | "i586" | "i686" => Some("x86"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rmlib_sysjava_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn fake_jdk(root: &Path, name: &str, release: &str) -> PathBuf {
        let home = root.join(name);
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::write(home.join("bin").join(JAVA_EXE), b"").unwrap();
        std::fs::write(home.join("release"), release).unwrap();
        home
    }

    #[test]
    fn real_path_can_be_started() {
        let dir = temp_dir("real_path");
        let home = fake_jdk(&dir, "jdk", "");

        let real = real_path(&home.join("bin").join("..")).unwrap();

        assert!(real.is_dir());
        assert!(!real.to_string_lossy().contains(".."));
        assert!(!real.to_string_lossy().starts_with(r"\\?\"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn major_of_reads_old_and_new_versions() {
        assert_eq!(major_of(&version_numbers("1.8.0_402")), Some(8));
        assert_eq!(major_of(&version_numbers("16")), Some(16));
        assert_eq!(major_of(&version_numbers("21.0.5")), Some(21));
        assert_eq!(major_of(&version_numbers("")), None);
    }

    #[test]
    fn arch_of_accepts_both_spellings() {
        assert_eq!(arch_of("amd64"), arch_of("x86_64"));
        assert_eq!(arch_of("aarch64"), Some("arm64"));
        assert_eq!(arch_of("i586"), Some("x86"));
        assert_eq!(arch_of("ppc64le"), None);
    }

    #[test]
    fn arm_wants_x64_for_old_java() {
        assert_eq!(wanted_java(OS::MacOs, Arch::Arm64, 8), Some((8, "x64")));
        assert_eq!(
            wanted_java(OS::Windows, Arch::Arm64, 21),
            Some((21, "arm64"))
        );
        assert_eq!(wanted_java(OS::Linux, Arch::Arm64, 16), Some((17, "arm64")));
        assert_eq!(wanted_java(OS::Unknown, Arch::X64, 21), None);
    }

    #[test]
    fn pick_java_takes_the_newest_matching_build() {
        let dir = temp_dir("newest");
        let old = fake_jdk(&dir, "old", "JAVA_VERSION=\"21.0.5\"\nOS_ARCH=\"x86_64\"\n");
        let new = fake_jdk(&dir, "new", "JAVA_VERSION=\"21.0.10\"\nOS_ARCH=\"amd64\"\n");
        let other = fake_jdk(
            &dir,
            "other",
            "JAVA_VERSION=\"25.0.1\"\nOS_ARCH=\"x86_64\"\n",
        );
        let homes = [old, new.clone(), other];

        assert_eq!(
            pick_java(&homes, 21, "x64"),
            Some(new.join("bin").join(JAVA_EXE))
        );
        assert_eq!(pick_java(&homes, 17, "x64"), None);
        assert_eq!(pick_java(&homes, 21, "arm64"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pick_java_skips_broken_homes() {
        let dir = temp_dir("broken");
        let ea = fake_jdk(
            &dir,
            "ea",
            "JAVA_VERSION=\"27\"\nJAVA_RUNTIME_VERSION=\"27-ea+13-1162\"\nOS_ARCH=\"x86_64\"\n",
        );
        let no_java = fake_jdk(&dir, "no_java", "JAVA_VERSION=\"27\"\nOS_ARCH=\"x86_64\"\n");
        std::fs::remove_file(no_java.join("bin").join(JAVA_EXE)).unwrap();
        let no_release = dir.join("no_release");
        std::fs::create_dir_all(no_release.join("bin")).unwrap();
        let homes = [ea, no_java, no_release, dir.join("missing")];

        assert_eq!(pick_java(&homes, 27, "x64"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
