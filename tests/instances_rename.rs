#![cfg(feature = "instances")]
//! One test, so that the environment it changes is seen by nothing else.

use std::fs::File;
use std::path::Path;

use rmlib::extra::instances::{InstanceError, Instances};
use rmlib::extra::profiles::InstanceConfig;

#[test]
fn rename_keeps_everything_and_renews_the_shortcut() {
    let tmp = tempfile::tempdir().unwrap();
    for (key, value) in [
        ("HOME", "home"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CONFIG_HOME", "config"),
    ] {
        // SAFETY: the only test of this binary
        unsafe { std::env::set_var(key, tmp.path().join(value)) };
    }
    let instances = Instances::at(tmp.path().join("instances"));
    let config = InstanceConfig {
        version_id: Some("1.21.1".into()),
        ..Default::default()
    };
    let mut old = instances.create("old one", &config).unwrap();
    old.config.java = Some(old.dir.join("jre/bin/java"));
    instances.save(&old).unwrap();
    instances.create("Taken", &config).unwrap();
    instances
        .snapshots("old one")
        .unwrap()
        .create(None, |_| {})
        .unwrap();
    std::fs::create_dir_all(old.dir.join("rml-playtime/sessions")).unwrap();
    std::fs::write(
        old.dir.join("rml-playtime/total.json"),
        r#"{"launches":2,"total_seconds":90}"#,
    )
    .unwrap();

    let entry = if cfg!(all(unix, not(target_os = "macos"))) {
        let launcher = Path::new("/usr/bin/rml");
        Some(
            instances
                .create_shortcut("old one", launcher, false)
                .unwrap()[0]
                .clone(),
        )
    } else {
        None
    };

    assert!(matches!(
        instances.rename("old one", "taken"),
        Err(InstanceError::AlreadyExists(_))
    ));
    assert!(matches!(
        instances.rename("old one", "old one"),
        Err(InstanceError::AlreadyExists(_))
    ));
    assert!(matches!(
        instances.rename("old one", "../out"),
        Err(InstanceError::InvalidName { .. })
    ));
    assert!(matches!(
        instances.rename("missing", "new"),
        Err(InstanceError::NotFound(_))
    ));
    let session = File::create(old.dir.join("rml-playtime/sessions/a.lock")).unwrap();
    session.lock().unwrap();
    assert!(matches!(
        instances.rename("old one", "new"),
        Err(InstanceError::Running(_))
    ));
    assert!(matches!(
        instances.delete("old one"),
        Err(InstanceError::Running(_))
    ));
    assert!(old.dir.is_dir());
    drop(session);

    let report = instances.rename("old one", "New name").unwrap();
    let new = report.instance;
    assert!(!old.dir.exists());
    assert_eq!(new.config.java, Some(new.dir.join("jre/bin/java")));
    assert_eq!(instances.playtime("New name").unwrap().total_seconds, 90);
    assert_eq!(
        instances
            .snapshots("New name")
            .unwrap()
            .list()
            .unwrap()
            .len(),
        1
    );
    assert!(
        report.shortcut_error.is_none(),
        "{:?}",
        report.shortcut_error
    );
    if let Some(entry) = entry {
        assert!(!entry.exists());
        let text = std::fs::read_to_string(&report.shortcuts[0]).unwrap();
        assert!(text.contains("\nName=New name\n"), "{text}");
        assert!(text.contains("run --instance-name \"New name\""), "{text}");
        assert!(text.contains("\nX-RML-Instance=New name\n"), "{text}");
        assert!(!text.contains("old one"), "{text}");
        assert_eq!(
            instances.remove_shortcut("New name").unwrap(),
            report.shortcuts
        );
    }
    // Only the case changes
    instances.rename("New name", "new name").unwrap();
    assert_eq!(instances.names().unwrap(), ["Taken", "new name"]);
}
