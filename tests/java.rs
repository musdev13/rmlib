#![cfg(feature = "core")]

mod common;

use common::{JavaHomeGuard, TempDir, fake_jdk};
use rmlib::core::java::{find_java, find_system_java, list_system_java, required_java};
use serde_json::json;

const JAVA: &str = if cfg!(windows) {
    "bin/java.exe"
} else {
    "bin/java"
};

#[test]
fn required_java_reads_java_version() {
    let req = required_java(&json!({
        "javaVersion": { "component": "java-runtime-delta", "majorVersion": 21 }
    }));
    assert_eq!(req.component, "java-runtime-delta");
    assert_eq!(req.major, 21);
}

#[test]
fn required_java_defaults_to_java_8() {
    let req = required_java(&json!({ "id": "1.6.4" }));
    assert_eq!(req.component, "jre-legacy");
    assert_eq!(req.major, 8);
}

#[test]
fn find_java_returns_installed_runtime() {
    let dir = TempDir::new("find_java");
    let java = dir.write(&format!("java-runtime-delta/{JAVA}"), b"");
    dir.write("java-runtime-delta/.version", b"21.0.1");

    assert_eq!(find_java("java-runtime-delta", dir.path()), Some(java));
}

#[test]
fn find_java_finds_macos_bundle() {
    let dir = TempDir::new("find_java_bundle");
    let mojang = dir.write(
        &format!("java-runtime-delta/jre.bundle/Contents/Home/{JAVA}"),
        b"",
    );
    dir.write("java-runtime-delta/.version", b"21.0.1");
    let temurin = dir.write(&format!("openjdk-21/Contents/Home/{JAVA}"), b"");
    dir.write("openjdk-21/.version", b"jdk-21.0.5+11");

    assert_eq!(find_java("java-runtime-delta", dir.path()), Some(mojang));
    assert_eq!(find_java("openjdk-21", dir.path()), Some(temurin));
}

#[test]
fn find_java_skips_unfinished_install() {
    let dir = TempDir::new("find_java_unfinished");
    dir.write(&format!("java-runtime-delta/{JAVA}"), b"");

    assert_eq!(find_java("java-runtime-delta", dir.path()), None);
}

#[test]
fn find_java_rejects_paths_as_component() {
    let dir = TempDir::new("find_java_component");
    dir.write(&format!("x/{JAVA}"), b"");
    dir.write("x/.version", b"1");

    assert_eq!(find_java("../x", &dir.join("sub")), None);
    assert_eq!(find_java("", dir.path()), None);
}

#[test]
fn find_system_java_reads_java_home() {
    let dir = TempDir::new("system_java_home");
    let java = fake_jdk(&dir.join("jdk"), musutils::os::get_arch().as_str());
    let _env = JavaHomeGuard::new(&dir.join("jdk"), &dir.join("home"));

    assert_eq!(find_system_java(99), Some(java));
    assert_eq!(find_system_java(98), None);
}

#[test]
fn list_system_java_returns_paths_that_can_be_started() {
    let dir = TempDir::new("system_java_list");
    fake_jdk(&dir.join("jdk"), musutils::os::get_arch().as_str());
    let _env = JavaHomeGuard::new(&dir.join("jdk"), &dir.join("home"));

    let found = list_system_java();
    let java = found.iter().find(|j| j.name == "system-java-99").unwrap();

    assert!(java.executable.is_file());
    assert!(!java.executable.to_string_lossy().starts_with(r"\\?\"));
}

#[test]
fn find_system_java_checks_the_architecture() {
    let dir = TempDir::new("system_java_arch");
    fake_jdk(&dir.join("jdk"), "ppc64le");
    let _env = JavaHomeGuard::new(&dir.join("jdk"), &dir.join("home"));

    assert_eq!(find_system_java(99), None);
}

#[test]
fn find_system_java_skips_java_home_without_release() {
    let dir = TempDir::new("system_java_no_release");
    fake_jdk(&dir.join("jdk"), musutils::os::get_arch().as_str());
    std::fs::remove_file(dir.join("jdk/release")).unwrap();
    let _env = JavaHomeGuard::new(&dir.join("jdk"), &dir.join("home"));

    assert_eq!(find_system_java(99), None);
}
