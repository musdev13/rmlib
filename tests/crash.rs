#![cfg(feature = "instances")]

mod common;

use std::fs::{self, File, FileTimes};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use common::TempDir;
use rmlib::extra::instances::crash::{
    Analysis, Confidence, CrashCause, CrashContext, Finding, analyze, inspect, inspect_file, mask,
    read_evidence,
};

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/crash")
        .join(name);
    fs::read_to_string(path).unwrap()
}

fn context() -> CrashContext {
    let mut context = CrashContext::default();
    context.instance = Some("fun".into());
    context.game_dir = Some("/games/fun".into());
    context
}

fn run(name: &str) -> Analysis {
    analyze(&fixture(name), &context())
}

fn first(analysis: &Analysis, cause: CrashCause) -> &Finding {
    analysis
        .findings
        .iter()
        .find(|f| f.cause == cause)
        .unwrap_or_else(|| panic!("no {cause:?} in {analysis:#?}"))
}

#[test]
fn every_cause_is_recognised() {
    use CrashCause::*;
    for (file, cause, command) in [
        ("java_version.log", WrongJava, Some("rml java install 21")),
        ("legacy_java.log", WrongJava, Some("rml java install 8")),
        ("fabric_java.log", WrongJava, Some("rml java install 21")),
        (
            "heap.txt",
            OutOfMemory,
            Some("rml instance edit fun --ram 6G"),
        ),
        (
            "metaspace.log",
            OutOfMemory,
            Some("rml instance edit fun --jvm-args=-XX:MaxMetaspaceSize=512M"),
        ),
        (
            "native_memory.log",
            OutOfMemory,
            Some("rml instance edit fun --ram 2G"),
        ),
        ("killed.log", Killed, Some("rml instance edit fun --ram 2G")),
        (
            "bad_xmx.log",
            InvalidJvmOption,
            Some("rml instance edit fun --ram 4G"),
        ),
        (
            "bad_option.log",
            InvalidJvmOption,
            Some("rml instance edit fun --unset jvm-args"),
        ),
        (
            "duplicates.log",
            DuplicateMods,
            Some("rml resman mods list --game-path /games/fun"),
        ),
        (
            "mixin.log",
            Mixin,
            Some("rml resman mods disable lithium --game-path /games/fun"),
        ),
        (
            "wrong_loader.log",
            WrongLoader,
            Some("rml resman mods list --game-path /games/fun"),
        ),
        (
            "missing_class.txt",
            MissingClass,
            Some("rml resman mods disable entityculling --game-path /games/fun"),
        ),
        ("opengl.log", Graphics, None),
        (
            "corrupt_jar.log",
            CorruptArchive,
            Some("rml resman mods remove --file /games/fun/mods/appleskin-fabric-3.0.jar"),
        ),
        (
            "corrupt_world.log",
            CorruptWorld,
            Some("rml resman worlds list --instance-name fun"),
        ),
        (
            "corrupt_chunk.log",
            CorruptWorld,
            Some("rml resman worlds list --instance-name fun"),
        ),
        ("auth.log", Authentication, Some("rml login ms refresh")),
        ("hs_err_driver.log", NativeCrash, None),
    ] {
        let analysis = run(file);
        assert!(!analysis.is_unknown(), "{file}: {analysis:#?}");
        let found = first(&analysis, cause);
        // Paths are joined with the separator of the system
        let shown = found.command.as_ref().map(|c| c.replace('\\', "/"));
        assert_eq!(shown.as_deref(), command, "{file}: {found:#?}");
        assert!(
            !found.evidence.is_empty() && !found.fix.is_empty(),
            "{file}"
        );
        assert_eq!(analysis.findings[0].confidence, found.confidence, "{file}");
    }
}

#[test]
fn details_of_the_findings() {
    let java = run("java_version.log");
    assert_eq!(
        first(&java, CrashCause::WrongJava).summary,
        "Java 21 is needed, the game ran on Java 17"
    );
    assert_eq!(
        first(&run("mixin.log"), CrashCause::Mixin).mods,
        ["lithium"]
    );
    assert_eq!(
        first(&run("hs_err_driver.log"), CrashCause::Graphics).evidence,
        "# C  [nvoglv64.dll+0xbdbe4]"
    );
    assert_eq!(
        first(&run("corrupt_jar.log"), CrashCause::CorruptArchive).mods,
        ["appleskin-fabric-3.0.jar"]
    );
    assert_eq!(
        first(&run("duplicates.log"), CrashCause::DuplicateMods).mods[0],
        "jei"
    );
}

#[test]
fn missing_dependencies_get_an_install_command() {
    let fabric = run("fabric_missing.log");
    let commands: Vec<_> = fabric
        .findings
        .iter()
        .map(|f| (f.cause, f.command.clone().unwrap()))
        .collect();
    let install = |name: &str| {
        (
            CrashCause::MissingDependency,
            format!(
                "rml modrinth install {name} --game-path /games/fun --game-version 1.21.1 --loader fabric --deps"
            ),
        )
    };
    assert_eq!(commands, [install("fabric-api"), install("sodium")]);
    assert_eq!(fabric.findings[0].mods, ["modmenu", "fabric-api"]);

    for (file, needed) in [
        ("neoforge_missing.log", "geckolib"),
        ("neoforge_missing_report.txt", "curios"),
    ] {
        let analysis = run(file);
        let found = first(&analysis, CrashCause::MissingDependency);
        assert!(found.mods.contains(&needed.to_string()), "{found:?}");
        assert!(
            found.command.as_ref().unwrap().contains(needed),
            "{found:?}"
        );
    }
}

#[test]
fn incompatible_fabric_mods() {
    let analysis = run("fabric_incompatible.log");
    let summaries: Vec<_> = analysis.findings.iter().map(|f| &f.summary).collect();
    assert_eq!(
        summaries,
        [
            "mod iris does not work with the installed version of sodium",
            "mod oldthing is for another Minecraft version",
            "mod newer needs another Fabric Loader version",
        ]
    );
}

#[test]
fn hints_are_not_presented_as_causes() {
    for file in ["auth_offline.log", "non_fabric.log"] {
        let analysis = run(file);
        assert!(analysis.is_unknown(), "{file}: {analysis:#?}");
        assert!(
            analysis
                .findings
                .iter()
                .all(|f| f.confidence == Confidence::Low)
        );
    }
    let unknown = run("unknown.log");
    assert!(unknown.findings.is_empty(), "{unknown:#?}");
    assert!(unknown.is_unknown());
    assert!(
        unknown
            .exceptions
            .iter()
            .any(|l| l.contains("NullPointerException")),
        "{unknown:#?}"
    );
    // Warnings of a working game are not findings
    let fine = analyze(
        "[main/WARN]: Mixin apply for mod foo failed: nothing\n[main/WARN]: java.lang.ClassNotFoundException: a.B\n[main/INFO]: Stopping!",
        &CrashContext::default(),
    );
    assert!(
        fine.findings.is_empty() && fine.exceptions.is_empty(),
        "{fine:#?}"
    );
}

#[test]
fn text_from_a_log_cannot_shape_a_command() {
    let text = "Mod 'x' (a;rm) 1 requires any version of b$(id), which is missing!\n\
                Mixin apply for mod --force failed x";
    for finding in analyze(text, &context()).findings {
        let command = finding.command.unwrap_or_default();
        assert!(!command.contains([';', '$']), "{command}");
        assert!(!command.contains("--force"), "{command}");
    }
}

#[test]
fn secrets_and_user_names_are_masked() {
    let jwt = "eyJraWQiOiJhYyJ9.eyJ4dWlkIjoiMjUzNSJ9.c2lnbmF0dXJl";
    let text = format!(
        "java.lang.IllegalStateException: --accessToken {jwt} (Session ID is token:0123456789abcdef0123:aaaa) at /home/steve/.minecraft and C:\\Users\\Alex Doe\\x\u{1b}[31m"
    );
    let masked = mask(&text);
    for secret in [jwt, "0123456789abcdef", "steve", "Alex", "\u{1b}"] {
        assert!(!masked.contains(secret), "{masked}");
    }
    assert!(masked.contains("/home/<user>/.minecraft"), "{masked}");
    let analysis = analyze(&text, &CrashContext::default());
    assert!(!format!("{analysis:?}").contains("steve"));
    assert_eq!(mask("the access_token is fine"), "the access_token is fine");
}

fn set_age(path: &Path, seconds: u64) {
    let time = SystemTime::now() - Duration::from_secs(seconds);
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_times(FileTimes::new().set_modified(time))
        .unwrap();
}

fn put(tmp: &TempDir, path: &str, fixture_name: &str) -> PathBuf {
    tmp.write(path, fixture(fixture_name).as_bytes())
}

#[test]
fn an_old_report_is_not_taken_for_the_last_run() {
    let tmp = TempDir::new("crash_old");
    let old = put(&tmp, "crash-reports/crash-old.txt", "heap.txt");
    set_age(&old, 3600);
    let log = put(&tmp, "logs/rml-latest.log", "bad_xmx.log");
    let previous = put(&tmp, "logs/latest.log", "mixin.log");
    set_age(&previous, 3000);

    let report = inspect(tmp.path(), &context()).unwrap();
    assert_eq!(report.sources, std::slice::from_ref(&log));
    assert_eq!(report.older, std::slice::from_ref(&old));
    assert_eq!(report.analysis.findings.len(), 1, "{report:#?}");
    assert_eq!(
        report.analysis.findings[0].cause,
        CrashCause::InvalidJvmOption
    );
    assert_eq!(report.analysis.findings[0].source, Some(log));

    let alone = inspect_file(&old, &context()).unwrap();
    assert_eq!(alone.analysis.findings[0].cause, CrashCause::OutOfMemory);
}

#[test]
fn the_reports_of_the_last_run_are_read() {
    let tmp = TempDir::new("crash_current");
    let report_file = put(&tmp, "crash-reports/crash-now.txt", "heap.txt");
    let native = put(&tmp, "hs_err_pid7.log", "hs_err_driver.log");
    let log = put(&tmp, "logs/rml-latest.log", "unknown.log");
    let report = inspect(tmp.path(), &context()).unwrap();
    assert_eq!(report.sources, [report_file, native, log]);
    assert!(report.older.is_empty());
    assert!(
        report
            .analysis
            .findings
            .iter()
            .any(|f| f.cause == CrashCause::OutOfMemory)
    );
}

#[test]
fn a_report_named_by_the_log_counts_and_a_newer_game_log_wins() {
    let tmp = TempDir::new("crash_named");
    let named = put(&tmp, "crash-reports/crash-named.txt", "heap.txt");
    set_age(&named, 3600);
    let rml = put(&tmp, "logs/rml-latest.log", "bad_xmx.log");
    set_age(&rml, 1800);
    let game = tmp.write(
        "logs/latest.log",
        b"#@!@# Game crashed! Crash report saved to: #@!@# /x/crash-reports/crash-named.txt\n",
    );
    let report = inspect(tmp.path(), &context()).unwrap();
    assert_eq!(report.sources, [named, game]);
}

#[test]
fn nothing_to_read() {
    let tmp = TempDir::new("crash_none");
    let report = inspect(tmp.path(), &context()).unwrap();
    assert!(report.sources.is_empty());
    assert!(report.analysis.findings.is_empty());
    assert!(inspect_file(&tmp.join("none"), &context()).is_err());
    assert!(inspect_file(tmp.path(), &context()).is_err());
}

#[test]
fn large_and_broken_logs_are_read_in_parts() {
    let tmp = TempDir::new("crash_large");
    let mut bytes = b"Loading Minecraft 1.21.1 with Fabric Loader 0.16.9\n\xff\xfe\n".to_vec();
    bytes.resize(bytes.len() + 8 * 1024 * 1024, b'x');
    bytes.extend_from_slice(b"\njava.lang.OutOfMemoryError: Java heap space\n");
    let path = tmp.write("big.log", &bytes);
    let text = read_evidence(&path).unwrap();
    assert!(text.len() < 6 * 1024 * 1024);
    assert!(text.starts_with("Loading Minecraft"));
    let report = inspect_file(&path, &context()).unwrap();
    assert_eq!(report.analysis.findings[0].cause, CrashCause::OutOfMemory);
}

fn found(name: &str, loader: &str, minecraft: &str) -> Analysis {
    let mut context = context();
    context.loader = Some(loader.into());
    context.minecraft = Some(minecraft.into());
    analyze(&fixture(name), &context)
}

#[test]
fn fml_dependency_wordings() {
    let analysis = found("tester/06_neoforge_missing.log", "neoforge", "1.21.1");
    let finding = first(&analysis, CrashCause::MissingDependency);
    assert_eq!(finding.mods, ["create", "architectury"]);
    for line in [
        "\tMod ID: 'b', Requested by: 'a', Expected range: '[1,)', Actual version: '[MISSING]'",
        "\tMod Id: 'b', Requested by: 'a', Expected range: '[1,)', Actual: NONE",
        "Mod §ea§r requires §6b§r 1.0 or above\n§7Currently, §6b§r§7 is §onot installed",
    ] {
        let line = line.replace("§6b§r§7 is §onot installed", "b is not installed");
        let analysis = analyze(&line, &context());
        assert_eq!(
            first(&analysis, CrashCause::MissingDependency).mods,
            ["a", "b"],
            "{line}"
        );
    }
}

#[test]
fn fabric_duplicates_name_both_files() {
    let analysis = found("tester/07_duplicate_mod.log", "fabric", "1.20.1");
    assert_eq!(
        first(&analysis, CrashCause::DuplicateMods).mods,
        [
            "journeymap",
            "journeymap-1.20.1-5.9.7-fabric.jar",
            "journeymap-1.20.1-5.9.6-fabric.jar"
        ]
    );
    let analysis = found("tester/05_fabric_incompatible.log", "fabric", "1.20.4");
    first(&analysis, CrashCause::IncompatibleMods);
}

#[test]
fn classes_of_another_loader() {
    let analysis = found("tester/09_wrong_loader_mod.log", "fabric", "1.21.1");
    let finding = first(&analysis, CrashCause::WrongLoader);
    assert_eq!(finding.confidence, Confidence::High);
    assert_eq!(analysis.findings.len(), 1, "{analysis:#?}");

    let trace = "java.lang.NoClassDefFoundError: net/fabricmc/api/ModInitializer\n\tat TRANSFORMER/somemod@1.0/a.B.c(B.java:1)\n";
    let mut context = context();
    context.loader = Some("neoforge".into());
    let analysis = analyze(trace, &context);
    let finding = first(&analysis, CrashCause::WrongLoader);
    assert_eq!(finding.mods, ["somemod"]);
    assert!(
        finding
            .command
            .as_ref()
            .unwrap()
            .contains("disable somemod")
    );

    // The loader's own classes, the old NeoForge packages and caught probes
    for (loader, minecraft, text) in [
        (
            "forge",
            "1.12.2",
            "java.lang.NoClassDefFoundError: net/minecraftforge/x/Y",
        ),
        (
            "fabric",
            "1.21.1",
            "java.lang.NoClassDefFoundError: net/fabricmc/x/Y",
        ),
        (
            "neoforge",
            "1.20.1",
            "java.lang.NoClassDefFoundError: net/minecraftforge/x/Y",
        ),
        (
            "fabric",
            "1.21.1",
            "[main/WARN]: Error loading class: net/minecraftforge/x/Y (java.lang.ClassNotFoundException: net/minecraftforge/x/Y)",
        ),
        (
            "fabric",
            "1.21.1",
            "[main/WARN]: probe failed\njava.lang.ClassNotFoundException: net.neoforged.fml.ModList",
        ),
    ] {
        context.loader = Some(loader.into());
        context.minecraft = Some(minecraft.into());
        let analysis = analyze(text, &context);
        assert!(
            analysis
                .findings
                .iter()
                .all(|f| f.cause != CrashCause::WrongLoader),
            "{text}: {analysis:#?}"
        );
    }
}

#[test]
fn a_damaged_mod_is_reinstalled_not_repaired() {
    let analysis = found("tester/12_corrupt_jar.log", "fabric", "1.20.1");
    let finding = first(&analysis, CrashCause::CorruptArchive);
    assert_eq!(finding.mods, ["fancymenu-3.0.1.jar"]);
    assert_eq!(
        finding.command.as_deref().unwrap().replace('\\', "/"),
        "rml resman mods remove --file /games/fun/mods/fancymenu-3.0.1.jar"
    );
    let library = analyze(
        "Invalid or corrupt jarfile /x/libraries/a/b/lib-1.jar",
        &context(),
    );
    let finding = first(&library, CrashCause::CorruptArchive);
    assert_eq!(finding.command, None);
    assert!(finding.summary.contains("game file lib-1.jar"));
}

#[test]
fn healthy_logs_stay_without_causes() {
    for file in [
        "tester/14_healthy_warnings.log",
        "tester/15_healthy_mixin_debug.log",
        "tester/17_healthy_clean_latest.log",
    ] {
        for loader in ["fabric", "neoforge"] {
            let analysis = found(file, loader, "1.21.1");
            assert!(analysis.findings.is_empty(), "{file}: {analysis:#?}");
        }
    }
    let harmless = analyze(
        "[main/INFO]: Duplicate mod entry merged\n[main/INFO]: Duplicate ID 'x' in x.jar\nDuplicate id value for 8!\nthis option is for Fabric users",
        &context(),
    );
    assert!(harmless.findings.is_empty(), "{harmless:#?}");
    // Every start of Forge for 26.4.1
    let forge = analyze(
        "Ignoring duplicate module on SecureModuleFinder: jtracy: Jar[jar:file:///C:/libs/com/mojang/jtracy/1.14.42/jtracy-1.14.42-natives-windows.jar!/]",
        &context(),
    );
    assert!(forge.findings.is_empty(), "{forge:#?}");
}

#[test]
fn a_chunk_that_failed_to_load_is_a_corrupt_world() {
    let log = "[Server thread/ERROR]: Failed to load chunk [12, -4]\n\
               java.io.IOException: Unexpected end of ZLIB input stream\n";
    let analysis = analyze(log, &context());
    assert!(
        first(&analysis, CrashCause::CorruptWorld)
            .evidence
            .contains("[12, -4]")
    );
}

#[test]
fn announced_tokens_are_masked_and_prose_is_not() {
    let secret = "Zq4f9aK2mVxW7pLr0TbN";
    for line in [
        format!("session token={secret}"),
        format!("Session Token {secret}"),
        format!("session token: \"{secret}\""),
        format!("?token={secret}&x=1"),
        "token=abcdefghijklmnopqrstuvwxyz".into(),
        format!("TOKEN: {secret}"),
        format!("Authorization: Bearer {secret}"),
        "id eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJl".into(),
    ] {
        let masked = mask(&line);
        assert!(
            !masked.contains(secret) && !masked.contains("abcdefghij") && !masked.contains("eyJ"),
            "{line} -> {masked}"
        );
    }
    for text in [
        "token count: 5",
        "token: expected identifier",
        "Unexpected token: com.example.parser.Identifier",
        "Bearer authentication is required",
        "the session token has expired",
        "tokens=12",
    ] {
        assert_eq!(mask(text), text);
    }
}

#[test]
fn a_quilt_instance_runs_mods_of_fabric_and_quilt() {
    let wrong = |loader: Option<&str>, text: &str| {
        let mut context = context();
        context.loader = loader.map(str::to_string);
        let analysis = analyze(text, &context);
        analysis
            .findings
            .iter()
            .any(|f| f.cause == CrashCause::WrongLoader)
    };
    let quilt = "[main/ERROR]: File mods/a.jar is a Quilt mod and cannot be loaded";
    let fabric = "[main/ERROR]: File mods/a.jar is a Fabric mod and cannot be loaded";
    let forge = "[main/ERROR]: File mods/a.jar is for Forge and cannot be loaded";
    for text in [quilt, fabric] {
        assert!(!wrong(Some("quilt"), text), "{text}");
        assert!(wrong(Some("neoforge"), text), "{text}");
    }
    assert!(wrong(Some("quilt"), forge));
    assert!(!wrong(Some("forge"), forge));
    assert!(wrong(Some("forge"), fabric));
    let own = "java.lang.NoClassDefFoundError: org/quiltmc/qsl/base/api/A";
    assert!(!wrong(Some("quilt"), own));
    assert!(wrong(Some("fabric"), own));
    let of_fabric = "java.lang.NoClassDefFoundError: net/fabricmc/api/ModInitializer";
    assert!(!wrong(Some("quilt"), of_fabric));

    // The loader is read from the log
    let start = "[main/INFO]: Loading Minecraft 1.20.1 with Quilt Loader 0.26.4\n";
    assert!(!wrong(None, &format!("{start}{quilt}")));
    let needs =
        "\tMod ID: 'forge', Requested by: 'a', Expected range: '[48,)', Actual version: '47.4.32'";
    for (start, setting) in [
        (
            "[main/INFO] [cp.mo.mo.Launcher/MODLAUNCHER]: ModLauncher running: args [--launchTarget, forgeclient, --fml.forgeVersion, 47.4.32, --fml.mcVersion, 1.20.1]",
            "--forge",
        ),
        (
            "[main/INFO] [cp.mo.mo.Launcher/MODLAUNCHER]: ModLauncher running: args [--fml.forgeVersion, 47.1.106, --fml.forgeGroup, net.neoforged]",
            "--neoforge",
        ),
        (
            "[main/INFO] [FML]: Forge Mod Loader version 14.23.5.2864 for Minecraft 1.12.2 loading",
            "--forge",
        ),
        (
            "[main/INFO] [cp.mo.mo.Launcher/MODLAUNCHER]: ModLauncher running: args [--version, 26.4.1, --versionType, release, --launchTarget, forge_client]",
            "--forge",
        ),
    ] {
        let analysis = analyze(&format!("{start}\n{needs}"), &context());
        let command = &first(&analysis, CrashCause::IncompatibleMods).command;
        assert!(command.as_ref().unwrap().contains(setting), "{command:?}");
    }
    let needs = "Mod 'A' (a) 1.0 requires version 0.27 or later of mod 'Quilt Loader' (quilt_loader), but only the wrong version is present: 0.26.4!";
    let analysis = analyze(&format!("{start}{needs}"), &context());
    let finding = first(&analysis, CrashCause::IncompatibleMods);
    assert!(finding.command.as_ref().unwrap().contains("--quilt"));
}
