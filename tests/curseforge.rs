#![cfg(feature = "curseforge")]

mod common;
#[path = "common/curseforge.rs"]
mod curseforge;

use std::fs;

use common::{HomeGuard, TempDir};
use curseforge::{KEY, Site};
use rmlib::extra::curseforge::{
    BlockedFile, CurseForge, CurseForgeError, FileFilters, InstallParams, InstallResult, Project,
    ProjectClass, ReleaseType, SearchOptions, SkipReason, find_downloaded, fingerprint,
};
use serde_json::json;

struct Fixture {
    site: Site,
    client: CurseForge,
    tmp: TempDir,
    // Holds the environment lock, which also covers the API variable
    _home: HomeGuard,
}

/// Mod 1 has files 11 to 13, of which 12 needs the library 2.
fn fixture(name: &str) -> Fixture {
    let tmp = TempDir::new(name);
    let home = HomeGuard::new(tmp.path());
    let site = Site::start();
    site.project(1, 6, "one").project(2, 6, "lib");
    site.file(11, 1, "one-1.jar", b"one 1", "1.21.1 Fabric");
    site.file(12, 1, "one-2.jar", b"one 2", "1.21.1 1.21 Fabric Client");
    site.file(13, 1, "one-3.jar", b"one 3", "1.21.1 NeoForge");
    site.file(21, 2, "lib.jar", b"lib", "1.21.1 Fabric");
    site.requires(12, &[2]);
    Fixture {
        site,
        client: CurseForge::new(KEY).unwrap(),
        tmp,
        _home: home,
    }
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    runtime.unwrap().block_on(future)
}

fn fabric() -> FileFilters {
    let mut filters = FileFilters::default();
    filters.game_version = Some("1.21.1".into());
    filters.loaders = vec!["fabric".into()];
    filters
}

impl Fixture {
    fn params(&self) -> InstallParams {
        let mut params = InstallParams::default();
        params.game_path = Some(self.tmp.join("game"));
        params.minecraft_version = Some("1.21.1".into());
        params.loaders = vec!["fabric".into()];
        params.install_required_dependencies = true;
        params
    }

    fn install(
        &self,
        slug: &str,
        params: &InstallParams,
    ) -> Result<InstallResult, CurseForgeError> {
        block_on(async {
            let project = self.client.find_project(slug, None).await?;
            self.client.install(&project, None, params).await
        })
    }

    fn mods(&self) -> Vec<String> {
        let entries = fs::read_dir(self.tmp.join("game/mods"))
            .into_iter()
            .flatten();
        let mut names: Vec<String> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

#[test]
fn projects_are_found_by_text_name_and_number() {
    let f = fixture("cf_search");
    f.site.project(3, 12, "one");
    let mut options = SearchOptions::default();
    options.query = Some("PROJECT".into());
    options.class = Some(ProjectClass::Mod);
    options.limit = Some(1);
    options.page = Some(2);
    let found = block_on(f.client.search(&options)).unwrap();
    assert_eq!((found.offset, found.limit, found.total_hits), (1, 1, 2));
    assert_eq!(found.hits[0].name, "Project lib");
    assert_eq!(found.hits[0].authors[0].name, "someone");

    let find = |name: &str, class| block_on(f.client.find_project(name, class));
    assert_eq!(find("2", None).unwrap().slug, "lib");
    assert_eq!(find("one", None).unwrap().id, 1);
    let pack = find("one", Some(ProjectClass::Resourcepack)).unwrap();
    assert_eq!(pack.class(), Some(ProjectClass::Resourcepack));
    assert!(matches!(
        find("none", None),
        Err(CurseForgeError::NotFound(_))
    ));
    assert!(matches!(
        find("999", None),
        Err(CurseForgeError::NotFound(_))
    ));
    for bad in ["", "../v1", "a b", "one?x=1"] {
        let error = find(bad, None).unwrap_err();
        assert!(
            matches!(error, CurseForgeError::InvalidArgument(_)),
            "{bad}"
        );
    }
    let categories = block_on(f.client.categories(Some(ProjectClass::Mod))).unwrap();
    assert_eq!(categories[1].class_id, Some(6));
}

#[test]
fn files_come_page_by_page_and_newest_first() {
    let f = fixture("cf_files");
    f.site.project(5, 6, "many");
    for id in 1000..1120 {
        f.site
            .file(id, 5, &format!("{id}.jar"), b"x", "1.21.1 Fabric");
    }
    f.site.set(1119, "releaseType", json!(3));
    f.site.set(1118, "isAvailable", json!(false));
    let mut filters = fabric();
    let files = block_on(f.client.project_files(5, &filters)).unwrap();
    assert_eq!(files.len(), 119);
    assert_eq!((files[0].id, files[118].id), (1119, 1000));
    let pages = f.site.requests();
    let asked = pages.iter().filter(|r| r.ends_with("/v1/mods/5/files"));
    assert_eq!(asked.count(), 3);

    // The list of the project names only the alpha
    filters.channel = ReleaseType::Release;
    let project = block_on(f.client.project(5)).unwrap();
    let newest = block_on(f.client.newest_files(&[project], &filters)).unwrap();
    assert_eq!(newest[&5].id, 1117);

    let both = block_on(f.client.projects(&[1, 2, 404])).unwrap();
    assert_eq!(both.len(), 2);
    let newest = block_on(f.client.newest_files(&both, &fabric())).unwrap();
    assert_eq!((newest[&1].id, newest[&2].id), (12, 21));
    let mut quilt = fabric();
    quilt.loaders = vec!["quilt".into()];
    assert!(
        block_on(f.client.newest_files(&both, &quilt))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_build_for_the_first_loader_is_preferred() {
    let f = fixture("cf_builds");
    let build = |id: u32, project: u32, release: &str, loader: &str| {
        let name = format!("mod-{}-{release}.jar", loader.to_lowercase());
        let versions = format!("1.21.1 {loader}");
        f.site.file(id, project, &name, name.as_bytes(), &versions);
        f.site.set(
            id,
            "displayName",
            json!(format!("Mod {release} ({loader})")),
        );
    };
    for project in 7..=9 {
        f.site.project(project, 6, &format!("builds-{project}"));
    }
    build(71, 7, "1.2", "Quilt");
    build(72, 7, "1.2", "Fabric");
    // An older release is no replacement
    build(81, 8, "1.1", "Quilt");
    build(82, 8, "1.2", "Fabric");
    build(91, 9, "1.2", "Quilt");
    build(92, 9, "1.2", "Fabric");
    build(93, 9, "1.3", "Quilt");
    f.site.set(93, "releaseType", json!(3));
    let newest = |loaders: &[&str], channel| {
        let mut projects = block_on(f.client.projects(&[7, 8, 9])).unwrap();
        let mut filters = FileFilters::default();
        filters.game_version = Some("1.21.1".into());
        filters.loaders = loaders.iter().map(|l| l.to_string()).collect();
        filters.channel = channel;
        let found = block_on(f.client.newest_files(&projects, &filters)).unwrap();
        projects
            .iter_mut()
            .for_each(|p| p.latest_files_indexes.clear());
        let again = block_on(f.client.newest_files(&projects, &filters)).unwrap();
        assert_eq!(again, found);
        [found[&7].id, found[&8].id, found[&9].id]
    };
    use ReleaseType::{Alpha, Release};
    assert_eq!(newest(&["quilt", "fabric"], Release), [71, 82, 91]);
    assert_eq!(newest(&["fabric", "quilt"], Release), [72, 82, 92]);
    assert_eq!(newest(&["quilt", "fabric"], Alpha), [71, 82, 93]);
}

#[test]
fn old_files_that_name_no_loader_are_for_forge() {
    let f = fixture("cf_old");
    f.site.project(7, 6, "old");
    f.site.file(71, 7, "old-1.jar", b"1", "1.7.10");
    f.site.file(72, 7, "old-2.jar", b"2", "1.7.10 Forge");
    f.site.file(73, 7, "old-3.jar", b"3", "1.7.10");
    f.site
        .file(74, 7, "old-3-fabric.jar", b"4", "1.7.10 Fabric");
    let mut project = block_on(f.client.project(7)).unwrap();
    let mut filters = FileFilters::default();
    filters.game_version = Some("1.7.10".into());
    let mut found = |loader: &str| {
        filters.loaders = vec![loader.into()];
        let all = block_on(f.client.project_files(7, &filters)).unwrap();
        let newest = block_on(f.client.newest_files(&[project.clone()], &filters)).unwrap();
        project.latest_files_indexes.clear();
        let again = block_on(f.client.newest_files(&[project.clone()], &filters)).unwrap();
        assert_eq!(newest, again);
        (all.iter().map(|f| f.id).collect::<Vec<_>>(), newest[&7].id)
    };
    assert_eq!(found("forge"), (vec![73, 72, 71], 73));
    assert_eq!(found("fabric"), (vec![74], 74));
}

#[test]
fn files_are_known_by_their_content() {
    let f = fixture("cf_fingerprint");
    let prints = [
        fingerprint(b"one 1"),
        fingerprint(b"own"),
        fingerprint(b"li b"),
    ];
    let found = block_on(f.client.files_by_fingerprints(&prints)).unwrap();
    let mut found: Vec<_> = found.iter().map(|m| (m.id, m.file.id)).collect();
    found.sort();
    assert_eq!(found, [(1, 11), (2, 21)]);
    assert!(
        block_on(f.client.files_by_fingerprints(&[]))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_mod_is_installed_with_what_it_needs() {
    let f = fixture("cf_install");
    f.site.requires(21, &[1, 404]);
    let done = f.install("one", &f.params()).unwrap();
    assert_eq!(f.mods(), ["lib.jar", "one-2.jar"]);
    assert_eq!(done.installed.len(), 2);
    assert_eq!(done.installed[0].bytes, 5);
    assert!(done.blocked.is_empty());
    assert_eq!(done.skipped[0].reason, SkipReason::ProjectUnresolved);

    let before = f.site.requests().len();
    f.install("one", &f.params()).unwrap();
    let again = f.site.requests().split_off(before);
    assert!(!again.iter().any(|r| r.contains("/files/21/")), "{again:?}");
    assert_eq!(f.mods().len(), 2);

    fs::write(f.tmp.join("game/mods/lib.jar"), "mine").unwrap();
    f.install("lib", &f.params()).unwrap();
    assert_eq!(f.mods(), ["lib (1).jar", "lib.jar", "one-2.jar"]);
    let mut params = f.params();
    params.overwrite = true;
    f.install("lib", &params).unwrap();
    assert_eq!(fs::read(f.tmp.join("game/mods/lib.jar")).unwrap(), b"lib");
}

#[test]
fn a_mod_is_not_installed_without_what_it_needs() {
    let f = fixture("cf_whole");
    let lib = f.site.lock().contents.remove("/files/21/lib.jar").unwrap();
    assert!(f.install("one", &f.params()).is_err());
    assert!(f.mods().is_empty());
    let file = ("/files/21/lib.jar".to_string(), lib);
    f.site.lock().contents.extend([file]);
    f.install("one", &f.params()).unwrap();
    assert_eq!(f.mods(), ["lib.jar", "one-2.jar"]);
}

#[test]
fn what_a_mod_needs_is_asked_about_at_once() {
    let f = fixture("cf_level");
    f.site.project(3, 6, "more").project(4, 12, "look");
    f.site.file(31, 3, "more.jar", b"more", "1.21.1 Fabric");
    f.site.file(41, 4, "look.zip", b"look", "1.21.1");
    f.site.requires(12, &[2, 3, 4]);
    let done = f.install("one", &f.params()).unwrap();
    assert_eq!(done.installed.len(), 4);
    assert_eq!(f.mods(), ["lib.jar", "more.jar", "one-2.jar"]);
    let requests = f.site.requests();
    let files = requests.iter().filter(|r| *r == "POST /v1/mods/files");
    // The mod, then all that it needs
    assert_eq!(files.count(), 2);
}

#[test]
fn only_what_fits_is_installed() {
    let f = fixture("cf_fits");
    let mut params = f.params();
    params.minecraft_version = Some("1.20.1".into());
    let error = f.install("one", &params).unwrap_err();
    let text = "no compatible file: one for Minecraft 1.20.1 with fabric";
    assert_eq!(error.to_string(), text);
    f.site.project(7, 4471, "pack");
    f.site.file(71, 7, "pack.zip", b"zip", "1.21.1");
    let error = f.install("pack", &f.params()).unwrap_err();
    assert!(matches!(error, CurseForgeError::UnsupportedContentType(_)));
    let error = f.install("one", &InstallParams::default()).unwrap_err();
    assert!(matches!(error, CurseForgeError::InvalidArgument(_)));
    f.site.project(8, 12, "look");
    f.site.file(81, 8, "look.zip", b"look", "1.21.1");
    f.install("look", &f.params()).unwrap();
    assert!(f.tmp.join("game/resourcepacks/look.zip").is_file());
}

#[test]
fn a_forbidden_file_is_named_and_taken_from_the_downloads() {
    let f = fixture("cf_blocked");
    f.site.forbid(2);
    let done = f.install("one", &f.params()).unwrap();
    assert_eq!(f.mods(), ["one-2.jar"]);
    let blocked = &done.blocked[0];
    assert_eq!((blocked.project_id, blocked.file_id), (2, 21));
    let page = "https://www.curseforge.com/minecraft/mc-mods/lib/files/21";
    assert_eq!(blocked.page, page);
    assert!(!f.site.requests().iter().any(|r| r.contains("/files/21/")));

    // Either of the two signs is enough
    f.site
        .set(21, "downloadUrl", json!("BASE/files/21/lib.jar"));
    assert_eq!(f.install("lib", &f.params()).unwrap().blocked.len(), 1);
    f.site.lock().projects[1]["allowModDistribution"] = json!(null);
    f.site.set(21, "downloadUrl", json!(""));
    assert_eq!(f.install("lib", &f.params()).unwrap().blocked.len(), 1);

    let downloads = f.tmp.join("downloads");
    fs::create_dir(&downloads).unwrap();
    let mut params = f.params();
    params.downloads = Some(downloads.clone());
    // Of the same size, but not it
    fs::write(downloads.join("lib.jar"), "LIB").unwrap();
    assert_eq!(f.install("lib", &params).unwrap().blocked.len(), 1);
    fs::write(downloads.join("lib (1).jar"), "lib").unwrap();
    let done = f.install("lib", &params).unwrap();
    assert!(done.blocked.is_empty());
    assert_eq!(f.mods(), ["lib.jar", "one-2.jar"]);
    assert_eq!(fs::read_dir(&downloads).unwrap().count(), 2);

    // It is there already, so no browser is needed
    let mut params = f.params();
    params.overwrite = true;
    let done = f.install("lib", &params).unwrap();
    assert!(done.blocked.is_empty());
    assert_eq!(done.installed.len(), 1);
}

#[test]
fn downloads_are_found_by_content_only() {
    let f = fixture("cf_downloads");
    let dir = f.tmp.join("in");
    fs::create_dir_all(dir.join("sub")).unwrap();
    fs::write(dir.join("sub/deep.jar"), "deep").unwrap();
    fs::write(dir.join("b"), "same").unwrap();
    let wanted = |content: &str| {
        let mut file = BlockedFile::default();
        file.sha1 = curseforge::sha1(content.as_bytes()).to_uppercase();
        file.size = content.len() as u64;
        file
    };
    let files = [wanted("deep"), wanted("same"), wanted("same")];
    let found = find_downloaded(&dir, &files).unwrap();
    assert_eq!(found, [None, Some(dir.join("b")), Some(dir.join("b"))]);
    assert!(find_downloaded(&f.tmp.join("none"), &files).is_err());
}

#[test]
fn the_page_of_a_file_is_on_the_site() {
    let page = |url: &str| {
        let project: Project =
            serde_json::from_value(json!({"id": 5, "links": {"websiteUrl": url}})).unwrap();
        project.file_page(9)
    };
    let own = "https://www.curseforge.com/minecraft/mc-mods/jei/";
    assert_eq!(page(own), format!("{own}files/9"));
    for bad in [
        "",
        "http://www.curseforge.com/minecraft/mc-mods/jei",
        "https://www.curseforge.com.example.com/jei",
        "javascript:alert(1)",
        "https://www.curseforge.com/a\u{1b}[31m",
    ] {
        assert_eq!(page(bad), "https://www.curseforge.com/projects/5", "{bad}");
    }
}

#[test]
fn the_key_stays_with_curseforge() {
    let f = fixture("cf_key");
    {
        let mut data = f.site.lock();
        data.contents
            .insert("/files/12/one-2.jar".into(), b"-> /edge/one-2.jar".to_vec());
        data.contents
            .insert("/edge/one-2.jar".into(), b"-> OTHER/one-2.jar".to_vec());
        let mut foreign = f.site.foreign.lock().unwrap();
        foreign
            .contents
            .insert("/one-2.jar".into(), b"one 2".to_vec());
    }
    f.install("one", &f.params()).unwrap();
    assert_eq!(f.mods(), ["lib.jar", "one-2.jar"]);
    let seen = f.site.foreign.lock().unwrap().seen.clone();
    assert_eq!(seen, [("GET /one-2.jar".to_string(), None)]);
    assert!(
        f.site
            .lock()
            .seen
            .iter()
            .all(|(_, key)| key.as_deref() == Some(KEY))
    );

    let moved = b"-> OTHER/v1/mods/1".to_vec();
    f.site.lock().contents.insert("/v1/mods/1".into(), moved);
    let error = block_on(f.client.project(1)).unwrap_err();
    assert!(matches!(error, CurseForgeError::Status { code: 302, .. }));
    assert_eq!(f.site.foreign.lock().unwrap().seen.len(), 1);

    let round = b"-> BASE/files/12/one-2.jar".to_vec();
    f.site
        .lock()
        .contents
        .insert("/edge/one-2.jar".into(), round);
    fs::remove_file(f.tmp.join("game/mods/one-2.jar")).unwrap();
    let error = f.install("one", &f.params()).unwrap_err();
    assert!(
        matches!(error, CurseForgeError::Status { code: 302, .. }),
        "{error}"
    );
}

#[test]
fn a_redirect_to_a_name_in_any_letters_is_followed() {
    let f = fixture("cf_letters");
    {
        let mut data = f.site.lock();
        let to = "-> /edge/l\u{ef}b.jar".into();
        data.contents.insert("/files/21/lib.jar".into(), to);
        data.contents
            .insert("/edge/l%C3%AFb.jar".into(), b"lib".to_vec());
    }
    f.install("lib", &f.params()).unwrap();
    assert_eq!(f.mods(), ["lib.jar"]);
}

#[test]
fn wrong_and_cut_files_leave_nothing() {
    let f = fixture("cf_wrong");
    let path = "/files/21/lib.jar".to_string();
    f.site.lock().contents.insert(path.clone(), b"bad".to_vec());
    let error = f.install("lib", &f.params()).unwrap_err();
    assert!(
        matches!(error, CurseForgeError::HashMismatch { .. }),
        "{error}"
    );
    assert!(f.mods().is_empty());

    f.site.lock().contents.insert(path.clone(), b"lib".to_vec());
    f.site.lock().cut.insert(path.clone(), 1);
    f.install("lib", &f.params()).unwrap();
    assert_eq!(f.mods(), ["lib.jar"]);
}

#[test]
fn names_and_files_without_a_hash_are_refused() {
    let f = fixture("cf_names");
    for name in ["../lib.jar", "a/b.jar", "C:lib.jar", "", "lib.jar."] {
        f.site.set(21, "fileName", json!(name));
        let error = f.install("lib", &f.params()).unwrap_err();
        assert!(
            matches!(error, CurseForgeError::InvalidResponse(_)),
            "{name}"
        );
    }
    f.site.set(21, "fileName", json!("lib.jar"));
    f.site
        .set(21, "hashes", json!([{"value": "d41d", "algo": 1}]));
    let error = f.install("lib", &f.params()).unwrap_err();
    assert!(error.to_string().contains("no SHA-1"), "{error}");
    assert!(f.mods().is_empty());
}

#[test]
fn refusals_are_told_apart_and_not_repeated() {
    let f = fixture("cf_refused");
    let wrong = CurseForge::new("wrong").unwrap();
    let error = block_on(wrong.project(1)).unwrap_err();
    assert!(matches!(error, CurseForgeError::Refused));
    let before = f.site.requests().len();
    let answer = |code, after| {
        f.site
            .lock()
            .fail
            .insert("/v1/mods/1".into(), (code, after));
        block_on(f.client.project(1)).unwrap_err()
    };
    let limited = answer(429, Some(7));
    assert_eq!(
        limited.to_string(),
        "too many requests to CurseForge, retry after 7s"
    );
    assert!(matches!(answer(403, None), CurseForgeError::Refused));
    assert!(matches!(
        answer(500, None),
        CurseForgeError::Status { code: 500, .. }
    ));
    assert_eq!(f.site.requests().len(), before + 3);

    // The servers of files answer 401 to a bad key
    f.site
        .lock()
        .fail
        .insert("/files/21/lib.jar".into(), (401, None));
    let error = f.install("lib", &f.params()).unwrap_err();
    assert!(matches!(error, CurseForgeError::Refused));
}
