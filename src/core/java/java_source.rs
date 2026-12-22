use musutils::os::{Arch, OS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JavaSource {
    // Platforms of the Mojang manifest, the first one that has the component wins
    Mojang(&'static [&'static str]),
    Temurin {
        os: &'static str,
        arch: &'static str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JavaProvider {
    Mojang,
    Adoptium,
    /// OpenJDK builds supplied by Eclipse Temurin through the Adoptium API.
    OpenJdk,
}

// ARM machines fall back to x64 builds like the official launcher: Rosetta and Windows 11 run them,
// and old versions ship only x64 natives anyway
pub(crate) fn java_source(os: OS, arch: Arch) -> Option<JavaSource> {
    match (os, arch) {
        (OS::Windows, Arch::X64) => Some(JavaSource::Mojang(&["windows-x64"])),
        (OS::Windows, Arch::X86) => Some(JavaSource::Mojang(&["windows-x86"])),
        (OS::Windows, Arch::Arm64) => Some(JavaSource::Mojang(&["windows-arm64", "windows-x64"])),
        (OS::Linux, Arch::X64) => Some(JavaSource::Mojang(&["linux"])),
        (OS::Linux, Arch::X86) => Some(JavaSource::Mojang(&["linux-i386"])),
        // Mojang has no Linux ARM64 builds
        (OS::Linux, Arch::Arm64) => Some(JavaSource::Temurin {
            os: "linux",
            arch: "aarch64",
        }),
        (OS::MacOs, Arch::X64) => Some(JavaSource::Mojang(&["mac-os"])),
        (OS::MacOs, Arch::Arm64) => Some(JavaSource::Mojang(&["mac-os-arm64", "mac-os"])),
        _ => None,
    }
}

pub(crate) fn java_source_for(provider: JavaProvider, os: OS, arch: Arch) -> Option<JavaSource> {
    if provider == JavaProvider::Mojang {
        return java_source(os, arch);
    }
    let (os, arch) = match (os, arch) {
        (OS::Windows, Arch::X64) => ("windows", "x64"),
        (OS::Windows, Arch::Arm64) => ("windows", "aarch64"),
        (OS::Linux, Arch::X64) => ("linux", "x64"),
        (OS::Linux, Arch::Arm64) => ("linux", "aarch64"),
        (OS::MacOs, Arch::X64) => ("mac", "x64"),
        (OS::MacOs, Arch::Arm64) => ("mac", "aarch64"),
        _ => return None,
    };
    Some(JavaSource::Temurin { os, arch })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arm_falls_back_to_x64() {
        assert_eq!(
            java_source(OS::MacOs, Arch::Arm64),
            Some(JavaSource::Mojang(&["mac-os-arm64", "mac-os"]))
        );
        assert_eq!(
            java_source(OS::Windows, Arch::Arm64),
            Some(JavaSource::Mojang(&["windows-arm64", "windows-x64"]))
        );
    }

    #[test]
    fn linux_arm64_uses_temurin() {
        assert_eq!(
            java_source(OS::Linux, Arch::Arm64),
            Some(JavaSource::Temurin {
                os: "linux",
                arch: "aarch64"
            })
        );
    }

    #[test]
    fn adoptium_and_openjdk_are_available_on_supported_platforms() {
        for provider in [JavaProvider::Adoptium, JavaProvider::OpenJdk] {
            assert_eq!(
                java_source_for(provider, OS::Windows, Arch::X64),
                Some(JavaSource::Temurin {
                    os: "windows",
                    arch: "x64"
                })
            );
            assert_eq!(
                java_source_for(provider, OS::MacOs, Arch::Arm64),
                Some(JavaSource::Temurin {
                    os: "mac",
                    arch: "aarch64"
                })
            );
        }
    }

    #[test]
    fn unknown_platform_has_no_source() {
        assert_eq!(java_source(OS::Linux, Arch::Arm), None);
        assert_eq!(java_source(OS::Unknown, Arch::X64), None);
    }
}
