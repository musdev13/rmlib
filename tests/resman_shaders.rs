#![cfg(feature = "resman-shaders")]
#[path = "common/mod.rs"]
mod common;
use common::TempDir;
use rmlib::extra::resman::shaders::{
    Priority, ShaderError, disable, enable, info_from_path, scan, scan_dir, toggle,
};
#[test]
fn scans_zip_and_directories_and_toggles() {
    let root = TempDir::new("shaders");
    let game = root.join("game");
    let dir = game.join("shaderpacks");
    std::fs::create_dir_all(dir.join("folder")).unwrap();
    std::fs::write(dir.join("pack.zip"), b"zipdata").unwrap();
    std::fs::write(dir.join("folder").join("shader.glsl"), b"shader").unwrap();
    let found = scan(&game).unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].size, 6);
    let path = dir.join("folder");
    let off = disable(&path).unwrap();
    assert!(!rmlib::extra::resman::shaders::is_enabled(&off));
    let on = enable(&off).unwrap();
    assert_eq!(on, path);
    let (off, enabled) = toggle(&on).unwrap();
    assert!(!enabled);
    assert!(off.exists());
}
#[test]
fn disabled_zip_and_missing_dir() {
    let root = TempDir::new("shader_missing");
    let dir = root.join("none");
    assert!(scan_dir(&dir).unwrap().is_empty());
    let z = root.join("x.zip.disabled");
    std::fs::write(&z, b"x").unwrap();
    let i = info_from_path(&z).unwrap();
    assert!(!i.enabled);
    assert_eq!(i.filename, "x.zip");
    assert!(matches!(
        info_from_path(&root.join("absent")),
        Err(ShaderError::NotFound(_))
    ));
}
#[test]
fn priority_parsing() {
    assert!(Priority::parse("local").is_ok());
    assert!(Priority::parse("invalid").is_err());
}

#[test]
fn priority_scan_uses_local_information() {
    let root = TempDir::new("shader_priority");
    let dir = root.join("packs");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("one.zip"), b"shader").unwrap();
    let priority = Priority::parse("local").unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let shaders = runtime
        .block_on(rmlib::extra::resman::shaders::scan_priority_dir(
            &dir,
            &priority,
            &Default::default(),
        ))
        .unwrap();
    assert_eq!(shaders.len(), 1);
    assert_eq!(shaders[0].filename, "one.zip");
}

#[test]
fn remove_takes_only_a_pack_file() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("blue.zip");
    zip::ZipWriter::new(std::fs::File::create(&source).unwrap())
        .finish()
        .unwrap();
    let dir = tmp.path().join("shaderpacks");
    let added = rmlib::extra::resman::shaders::add(&source, &dir).unwrap();
    let unpacked = dir.join("unpacked.zip");
    std::fs::create_dir(&unpacked).unwrap();
    let other = dir.join("notes.txt");
    std::fs::write(&other, "").unwrap();
    for path in [&unpacked, &other, &dir.join("missing.zip")] {
        assert!(rmlib::extra::resman::shaders::remove(path).is_err());
    }
    #[cfg(unix)]
    {
        let link = dir.join("link.zip");
        std::os::unix::fs::symlink(&source, &link).unwrap();
        assert!(rmlib::extra::resman::shaders::remove(&link).is_err());
    }
    rmlib::extra::resman::shaders::remove(&added).unwrap();
    assert!(!added.exists() && unpacked.exists() && source.exists());
}
