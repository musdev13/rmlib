//! One rule per kind of failure. Every rule quotes the line it rests on.

use super::analyze::{Confidence, CrashCause, CrashContext, Finding, shorten};

/// Ids that are the game or the platform, not mods.
const PLATFORM: [&str; 11] = [
    "minecraft",
    "neoforge",
    "forge",
    "fabricloader",
    "fabric-loader",
    "quilt_loader",
    "quilt-loader",
    "java",
    "fml",
    "javafml",
    "mixin",
];
const GRAPHICS_LIBRARIES: [&str; 14] = [
    "nvoglv",
    "nvwgf",
    "atio6axx",
    "atig6pxx",
    "amdvlk",
    "ig4icd",
    "ig75icd",
    "ig9icd",
    "igxelp",
    "libnvidia",
    "libGLX",
    "radeonsi",
    "iris_dri",
    "libgallium",
];

pub(super) fn is_warning(line: &str) -> bool {
    line.contains("/WARN]") || line.contains("[WARN]") || line.contains(" WARN]")
}

pub(super) fn detect_game(lines: &[&str], context: &mut CrashContext) {
    for line in lines.iter().take(2000) {
        if let Some(rest) = after(line, "Loading Minecraft ") {
            let mut words = rest.split_whitespace();
            if context.minecraft.is_none() {
                context.minecraft = words.next().map(str::to_string);
            }
            for (name, id) in [("Fabric Loader", "fabric"), ("Quilt Loader", "quilt")] {
                if rest.contains(name) && context.loader.is_none() {
                    context.loader = Some(id.into());
                }
            }
        }
        if context.loader.is_none()
            && (line.contains("--fml.neoForgeVersion") || line.contains("net.neoforged"))
        {
            context.loader = Some("neoforge".into());
        }
        // That of NeoForge for 1.20.1 is above: it has both
        if context.loader.is_none()
            && [
                "--fml.forgeVersion",
                "--launchTarget, forge_",
                "Forge Mod Loader version ",
            ]
            .iter()
            .any(|marker| line.contains(marker))
        {
            context.loader = Some("forge".into());
        }
    }
}

fn after<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    line.find(marker).map(|at| &line[at + marker.len()..])
}

/// [`after`] ignoring the case; `marker` is lowercase.
fn after_ci<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    // ASCII lowercasing keeps every byte where it was
    line.to_ascii_lowercase()
        .find(marker)
        .map(|at| &line[at + marker.len()..])
}

fn contains_ci(line: &str, marker: &str) -> bool {
    after_ci(line, marker).is_some()
}

/// Progress messages, which do not report a failure.
fn is_info(line: &str) -> bool {
    ["/INFO]", "/DEBUG]", "/TRACE]"]
        .iter()
        .any(|level| line.contains(level))
}

/// Jars of the game and of the loaders, which stack traces name too.
fn is_platform_jar(jar: &str) -> bool {
    [
        "client",
        "server",
        "minecraft",
        "fabric-loader",
        "quilt-loader",
        "neoforge",
        "forge-",
        "fmlcore",
        "fmlloader",
        "modlauncher",
        "bootstraplauncher",
        "securejarhandler",
        "sponge-mixin",
        "rt.jar",
    ]
    .iter()
    .any(|start| jar.to_ascii_lowercase().starts_with(start))
}

/// The text up to the first of `ends`.
fn until<'a>(text: &'a str, ends: &[char]) -> &'a str {
    text.split(|c| ends.contains(&c)).next().unwrap_or(text)
}

fn number(text: &str) -> Option<u32> {
    until(text.trim_start(), &['.', ' ', ',', ')', '!', ';'])
        .parse()
        .ok()
}

/// A mod id that is safe to put into a suggested command.
fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn add_mod(mods: &mut Vec<String>, name: &str) {
    let name = name.trim();
    if !name.is_empty()
        && name.len() <= 100
        && !PLATFORM.contains(&name)
        && !mods.iter().any(|m| m == name)
    {
        mods.push(name.to_string());
    }
}

/// The names of the jar files a line mentions.
fn jars(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (at, _) in line.match_indices(".jar") {
        let head = &line[..at + 4];
        let start = head
            .rfind(['/', '\\', ' ', '[', '(', '\'', '"', ':', ',', '#'])
            .map_or(0, |i| i + 1);
        if head.len() - start > 4 {
            add_mod(&mut found, &head[start..]);
        }
    }
    found
}

pub(super) fn suspected_mods(lines: &[&str]) -> Vec<String> {
    let mut mods = Vec::new();
    for line in lines.iter().filter(|l| !is_warning(l)) {
        if let Some(list) = after(line, "Suspected Mods: ") {
            for entry in list.split("), ") {
                if let Some(id) = after(entry, "(") {
                    add_mod(&mut mods, until(id, &[')']));
                }
            }
        }
        if let Some(rest) = after(line, "TRANSFORMER/") {
            add_mod(&mut mods, until(rest, &['@', '/', ' ']));
        }
        // Fabric: "due to errors, provided by 'modid'"; NeoForge: "ModID: modid,"
        for marker in ["provided by '", "ModID: "] {
            if let Some(rest) = after(line, marker) {
                let id = until(rest, &['\'', ',', ' ']);
                if is_id(id) {
                    add_mod(&mut mods, id);
                }
            }
        }
        // Names of injected methods: handler$abc000$modid$method
        for marker in ["handler$", "redirect$", "modify$", "wrapOperation$"] {
            if let Some(rest) = after(line, marker) {
                let mut parts = rest.split('$');
                if let (Some(_), Some(id), Some(_)) = (parts.next(), parts.next(), parts.next())
                    && is_id(id)
                {
                    add_mod(&mut mods, id);
                }
            }
        }
    }
    mods
}

fn quote(arg: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "-_./:=+~\\".contains(c);
    if !arg.is_empty() && arg.chars().all(plain) {
        arg.to_string()
    } else if cfg!(windows) {
        format!("\"{}\"", arg.replace('"', ""))
    } else if let Some(rest) = arg.strip_prefix("~/") {
        // Quoted as a whole the shell would not expand it; rml does
        format!("'~/{}'", rest.replace('\'', r"'\''"))
    } else {
        format!("'{}'", arg.replace('\'', r"'\''"))
    }
}

struct Rules<'a> {
    lines: &'a [&'a str],
    context: &'a CrashContext,
    suspected: &'a [String],
    findings: Vec<Finding>,
}

impl<'a> Rules<'a> {
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        cause: CrashCause,
        confidence: Confidence,
        line: &str,
        summary: impl Into<String>,
        mods: Vec<String>,
        fix: impl Into<String>,
        command: Option<String>,
    ) {
        let summary = super::mask::mask(&summary.into());
        if self.findings.iter().any(|f| {
            f.cause == cause && (f.summary == summary || (mods.is_empty() && f.mods.is_empty()))
        }) {
            return;
        }
        self.findings.push(Finding {
            cause,
            confidence,
            summary,
            evidence: shorten(line),
            mods,
            fix: super::mask::mask(&fix.into()),
            command: command.map(|c| super::mask::mask(&c)),
            source: None,
        });
    }

    /// The first line that is not a warning and has one of the markers.
    fn find(&self, markers: &[&str]) -> Option<&'a str> {
        self.lines
            .iter()
            .copied()
            .find(|l| !is_warning(l) && markers.iter().any(|m| l.contains(m)))
    }

    fn game_path(&self) -> String {
        match &self.context.game_dir {
            Some(dir) => format!(
                " --game-path {}",
                quote(&super::mask::mask(&dir.to_string_lossy()))
            ),
            None => String::new(),
        }
    }

    /// `rml instance edit <name> <options>`, if the game is an instance.
    fn edit(&self, options: &str) -> Option<String> {
        let name = self.context.instance.as_ref()?;
        Some(format!("rml instance edit {} {options}", quote(name)))
    }

    fn disable(&self, id: &str) -> Option<String> {
        is_id(id).then(|| format!("rml resman mods disable {id}{}", self.game_path()))
    }

    fn list_mods(&self) -> Option<String> {
        Some(format!("rml resman mods list{}", self.game_path()))
    }

    fn install_mod(&self, id: &str) -> Option<String> {
        if !is_id(id) {
            return None;
        }
        // The ids mods use for these are not always their project names
        let slug = match id {
            "fabric" => "fabric-api",
            "quilted_fabric_api" => "qvIfYCYJ",
            _ => id,
        };
        let mut command = format!("rml modrinth install {slug}{}", self.game_path());
        if let Some(version) = self.context.minecraft.as_deref().filter(|v| {
            v.chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
        }) {
            command.push_str(&format!(" --game-version {version}"));
        }
        if let Some(loader) = self.context.loader.as_deref().filter(|l| is_id(l)) {
            command.push_str(&format!(" --loader {loader}"));
        }
        command.push_str(" --deps");
        Some(command)
    }

    fn java(&mut self, line: &str, needed: Option<u32>, running: Option<u32>, mods: Vec<String>) {
        let summary = match (needed, running) {
            (Some(n), Some(r)) => format!("Java {n} is needed, the game ran on Java {r}"),
            (Some(n), None) => format!("Java {n} is needed"),
            _ => "the Java version does not fit this game".to_string(),
        };
        let fix = match (needed, &self.context.instance) {
            (Some(n), Some(_)) => format!(
                "install Java {n} and select it with `rml instance edit … --java <runtime>` (names: `rml java list`); without a `java` setting rml picks the version's own Java"
            ),
            (Some(n), None) => format!("run the game with Java {n}"),
            _ => "use the Java version this Minecraft version asks for".to_string(),
        };
        let command = needed.map(|n| format!("rml java install {n}"));
        self.add(
            CrashCause::WrongJava,
            Confidence::High,
            line,
            summary,
            mods,
            fix,
            command,
        );
    }

    fn java_version(&mut self) {
        if let Some(line) = self.find(&["UnsupportedClassVersionError"]) {
            // Class file versions are the Java release plus 44
            let release = |text: Option<&str>| {
                text.and_then(number)
                    .and_then(|major| major.checked_sub(44))
            };
            let needed = release(after(line, "class file version "));
            let running = release(after(line, "class file versions up to "));
            self.java(line, needed, running, Vec::new());
        }
        if let Some(line) = self.find(&[
            "cannot be cast to class java.net.URLClassLoader",
            "cannot be cast to java.net.URLClassLoader",
        ]) {
            self.java(line, Some(8), None, Vec::new());
        }
    }

    fn memory(&mut self) {
        let ram =
            "give the game more memory, for example 6G (not more than the computer can spare)";
        if let Some(line) = self.find(&[
            "OutOfMemoryError: Metaspace",
            "OutOfMemoryError: Compressed class space",
        ]) {
            self.add(
                CrashCause::OutOfMemory,
                Confidence::High,
                line,
                "the JVM ran out of metaspace (memory for classes)",
                Vec::new(),
                "raise the metaspace limit; --jvm-args replaces the current JVM arguments, so repeat the ones to keep",
                self.edit("--jvm-args=-XX:MaxMetaspaceSize=512M"),
            );
        } else if let Some(line) = self.find(&[
            "insufficient memory for the Java Runtime Environment",
            "Native memory allocation (",
            "OutOfMemoryError: unable to create",
            "Could not reserve enough space",
        ]) {
            self.add(
                CrashCause::OutOfMemory,
                Confidence::High,
                line,
                "the system could not give the JVM the memory it asked for",
                Vec::new(),
                "close other programs or lower the memory of the game",
                self.edit("--ram 2G"),
            );
        } else if let Some(line) =
            self.find(&["java.lang.OutOfMemoryError", "GC overhead limit exceeded"])
        {
            self.add(
                CrashCause::OutOfMemory,
                Confidence::High,
                line,
                "the game ran out of Java memory",
                Vec::new(),
                ram,
                self.edit("--ram 6G"),
            );
        }
        if let Some(line) = self.find(&[
            "(SIGKILL)",
            "exited with status: exit status: 137",
            "Out of memory: Killed process",
        ]) {
            self.add(
                CrashCause::Killed,
                Confidence::Medium,
                line,
                "the system or a user killed the game; on Linux this is usually the out-of-memory killer",
                Vec::new(),
                "check the system log; if memory ran out, lower the memory of the game or close other programs",
                self.edit("--ram 2G"),
            );
        }
    }

    fn jvm_options(&mut self) {
        let Some(line) = self.find(&[
            "Unrecognized VM option",
            "Unrecognized option:",
            "Invalid maximum heap size",
            "Invalid initial heap size",
            "Initial heap size set to a larger value",
            "Too small maximum heap",
            "Too small initial heap",
            "exceeds the maximum representable size",
            "Improperly specified VM option",
            "Invalid thread stack size",
            "Command-line option unrecognised",
            "Could not create the Java Virtual Machine",
        ]) else {
            return;
        };
        let heap = line.contains("heap") || line.contains("-Xm");
        let (fix, command) = if heap {
            (
                "set a valid memory size such as 4G; also check the JVM arguments for -Xms and -Xmx",
                self.edit("--ram 4G"),
            )
        } else {
            (
                "remove or correct the option; some options exist only in other Java versions",
                self.edit("--unset jvm-args"),
            )
        };
        self.add(
            CrashCause::InvalidJvmOption,
            Confidence::High,
            line,
            "Java refused to start because of its options",
            Vec::new(),
            fix,
            command,
        );
    }

    /// `Mod 'Name' (id) 1.0 requires <range> of <dependency>, which is missing!`
    fn fabric_dependencies(&mut self) {
        for line in self.lines {
            let Some(rest) = after(line, "Mod '") else {
                continue;
            };
            let Some(id) = after(rest, "' (").map(|r| until(r, &[')'])) else {
                continue;
            };
            let missing = rest.contains("which is missing");
            let wrong = rest.contains("wrong version is present");
            let breaks = ["is incompatible with", " conflicts with", " breaks "]
                .iter()
                .any(|m| rest.contains(m));
            if !(missing || wrong || breaks) {
                continue;
            }
            // The dependency is the last thing named before the verdict
            let relation = [
                " requires ",
                "is incompatible with",
                " conflicts with",
                " breaks ",
            ]
            .iter()
            .find_map(|m| after(rest, m))
            .unwrap_or_default();
            let head = relation.split(", ").next().unwrap_or(relation);
            let target = after(head, " of ").unwrap_or(head);
            let target = target.strip_prefix("mod ").unwrap_or(target);
            let dependency = match after(target, "' (") {
                Some(id) => until(id, &[')']),
                None => until(target, &[' ', ',', '!']).trim_matches('\''),
            };
            let mut mods = Vec::new();
            add_mod(&mut mods, id);
            if dependency == "java" {
                let needed = after(relation, "version ").and_then(number);
                let running = after(rest, "is present: ").and_then(number);
                self.java(line, needed, running, mods);
            } else if dependency == "minecraft" {
                let command = self.disable(id);
                self.add(
                    CrashCause::IncompatibleMods,
                    Confidence::High,
                    line,
                    format!("mod {id} is for another Minecraft version"),
                    mods,
                    "get the release of the mod for this Minecraft version, or disable it",
                    command,
                );
            } else if dependency == "quilt_loader"
                || dependency == "fabricloader"
                || dependency == "fabric-loader"
            {
                // Quilt stands in for the Fabric Loader
                let quilt =
                    dependency == "quilt_loader" || self.context.loader.as_deref() == Some("quilt");
                let (name, flag) = if quilt {
                    ("Quilt", "--quilt")
                } else {
                    ("Fabric", "--fabric")
                };
                let command = self.edit(flag);
                self.add(
                    CrashCause::IncompatibleMods,
                    Confidence::High,
                    line,
                    format!("mod {id} needs another {name} Loader version"),
                    mods,
                    format!("use the latest {name} Loader"),
                    command,
                );
            } else if breaks || wrong {
                add_mod(&mut mods, dependency);
                let command = self.disable(id);
                self.add(
                    CrashCause::IncompatibleMods,
                    Confidence::High,
                    line,
                    format!("mod {id} does not work with the installed version of {dependency}"),
                    mods,
                    "change the version of one of the two mods, or disable one",
                    command,
                );
            } else {
                add_mod(&mut mods, dependency);
                let command = self.install_mod(dependency);
                self.add(
                    CrashCause::MissingDependency,
                    Confidence::High,
                    line,
                    format!("mod {id} needs {dependency}, which is not installed"),
                    mods,
                    format!("install {dependency} (its Modrinth name may differ: `rml modrinth search`), or disable {id}"),
                    command,
                );
            }
        }
    }

    fn neoforge_dependency(&mut self, line: &str, id: &str, by: &str, missing: bool) {
        let mut mods = Vec::new();
        add_mod(&mut mods, by);
        add_mod(&mut mods, id);
        if id == "java" {
            self.java(line, None, None, mods);
        } else if id == "minecraft" {
            let command = self.disable(by);
            self.add(
                CrashCause::IncompatibleMods,
                Confidence::High,
                line,
                format!("mod {by} is for another Minecraft version"),
                mods,
                "get the release of the mod for this Minecraft version, or disable it",
                command,
            );
        } else if id == "neoforge" || id == "forge" {
            let forge = self.context.loader.as_deref() == Some("forge");
            let (name, setting) = match forge {
                true => ("Forge", "--forge"),
                false => ("NeoForge", "--neoforge"),
            };
            let command = self.edit(setting);
            self.add(
                CrashCause::IncompatibleMods,
                Confidence::High,
                line,
                format!("mod {by} needs another {name} version"),
                mods,
                format!("use a {name} release the mod accepts"),
                command,
            );
        } else if missing {
            let command = self.install_mod(id);
            self.add(
                CrashCause::MissingDependency,
                Confidence::High,
                line,
                format!("mod {by} needs {id}, which is not installed"),
                mods,
                format!("install {id} (its Modrinth name may differ: `rml modrinth search`), or disable {by}"),
                command,
            );
        } else {
            let command = self.disable(by);
            self.add(
                CrashCause::IncompatibleMods,
                Confidence::High,
                line,
                format!("mod {by} does not accept the installed version of {id}"),
                mods,
                "change the version of one of the two mods",
                command,
            );
        }
    }

    fn neoforge_dependencies(&mut self) {
        for (i, line) in self.lines.iter().enumerate() {
            // Mod ID: 'a', Requested by: 'b', Expected range: '[1,)', Actual version: '[MISSING]'
            // Some loaders write "Mod Id:" and "Actual: NONE"
            if let (Some(id), Some(by)) = (
                after_ci(line, "mod id: '"),
                after_ci(line, "requested by: '"),
            ) {
                let missing = [
                    "[missing]",
                    "actual: none",
                    "actual version: 'none'",
                    "actual version: 'null'",
                    "actual: 'none'",
                ]
                .iter()
                .any(|m| contains_ci(line, m));
                self.neoforge_dependency(line, until(id, &['\'']), until(by, &['\'']), missing);
            }
            // Crash reports and the error screen: "Mod b requires a 1.0 or above",
            // then "Currently, a is not installed"
            if let Some(rest) = after(line, "Mod ")
                && let Some((by, needs)) = rest
                    .split_once(" requires ")
                    .or_else(|| rest.split_once(" only supports "))
                && let Some(next) = self.lines[i + 1..]
                    .iter()
                    .take(3)
                    .find(|l| contains_ci(l, "currently, "))
                && is_id(by)
            {
                let id = until(needs, &[' ']);
                if is_id(id) {
                    self.neoforge_dependency(line, id, by, contains_ci(next, "is not installed"));
                }
            }
            if contains_ci(line, "needs language provider") && !is_warning(line) {
                let mods = jars(line);
                let command = self.list_mods();
                self.add(
                    CrashCause::IncompatibleMods,
                    Confidence::High,
                    line,
                    "a mod file is made for another loader version",
                    mods,
                    "get the release of the mod for this loader and game version, or remove it",
                    command,
                );
            }
        }
    }

    fn duplicates(&mut self) {
        for (i, line) in self.lines.iter().enumerate() {
            let named = [
                "duplicate mod",
                "duplicate versions for mod",
                "duplicate mandatory mod",
            ]
            .iter()
            .any(|m| contains_ci(line, m))
                // Forge says so of libraries and goes on
                && !contains_ci(line, "ignoring duplicate module");
            // Fabric: "Duplicate ID 'x' found in a.jar and b.jar"
            let in_files = after_ci(line, "duplicate id '").filter(|_| {
                self.lines[i..]
                    .iter()
                    .take(3)
                    .any(|l| contains_ci(l, ".jar"))
            });
            if is_warning(line) || is_info(line) || !(named || in_files.is_some()) {
                continue;
            }
            let mut mods = Vec::new();
            if let Some(id) = in_files {
                add_mod(&mut mods, until(id, &['\'']));
            }
            // A single-line message names everything itself; a list follows otherwise
            let lines = if in_files.is_some() && jars(line).len() > 1 {
                1
            } else {
                12
            };
            for next in self.lines[i..].iter().take(lines) {
                if let Some(id) = after_ci(next, "mod id: '") {
                    add_mod(&mut mods, until(id, &['\'']));
                }
                if let Some(id) = after_ci(next, "for mod id ") {
                    add_mod(
                        &mut mods,
                        until(id.trim_start_matches('\''), &['\'', ' ', ':']),
                    );
                }
                if !next.trim_start().starts_with("at ") {
                    for jar in jars(next) {
                        add_mod(&mut mods, &jar);
                    }
                }
            }
            let command = self.list_mods();
            let names = if mods.is_empty() {
                "a mod".to_string()
            } else {
                mods.join(", ")
            };
            self.add(
                CrashCause::DuplicateMods,
                Confidence::High,
                line,
                format!("installed more than once: {names}"),
                mods,
                "keep one file of each mod and remove the others with `rml resman mods remove --file <jar>`",
                command,
            );
            return;
        }
        if let Some(line) = self
            .find(&["export package"])
            .filter(|l| l.contains("Modules "))
        {
            let command = self.list_mods();
            self.add(
                CrashCause::IncompatibleMods,
                Confidence::Medium,
                line,
                "two mods bring the same code",
                Vec::new(),
                "disable one of the two named modules",
                command,
            );
        }
    }

    fn mixins(&mut self) {
        let fatal = |line: &str| {
            !is_warning(line)
                && ((line.contains("Mixin apply") && line.contains("failed"))
                    || line.contains("FAILED during")
                    || line.contains("MixinApplyError")
                    || line.contains("InvalidMixinException")
                    || line.contains("InvalidInjectionException")
                    || line.contains("InjectionError: ")
                    || line.contains("Critical injection failure")
                    || line.contains("MixinTransformerError")
                    || line.contains("MixinPreProcessorException"))
        };
        let lines: Vec<&str> = self.lines.iter().copied().filter(|l| fatal(l)).collect();
        let Some(&first) = lines.first() else {
            return;
        };
        // The line naming the mod may be a later `Caused by`
        let named = lines.iter().find_map(|line| {
            let id = after(line, "from mod ")
                .map(|r| until(r, &[' ', ']', ':', ',']))
                .or_else(|| after(line, "Mixin apply for mod ").map(|r| until(r, &[' '])))
                .or_else(|| {
                    let head = line
                        .split(".mixins.json")
                        .next()
                        .filter(|h| h.len() < line.len())?;
                    head.rsplit(['[', ' ', '(']).next()
                })?;
            (is_id(id) && !PLATFORM.contains(&id)).then_some((*line, id))
        });
        match named {
            Some((line, id)) => {
                let command = self.disable(id);
                self.add(
                    CrashCause::Mixin,
                    Confidence::High,
                    line,
                    format!("the code changes (mixins) of mod {id} could not be applied"),
                    vec![id.to_string()],
                    "update the mod to a release for this game version, or disable it",
                    command,
                );
            }
            None => {
                let command = self.list_mods();
                self.add(
                    CrashCause::Mixin,
                    Confidence::Medium,
                    first,
                    "a mod failed to change the game code; the log does not say which",
                    Vec::new(),
                    "disable recently added or updated mods one at a time",
                    command,
                );
            }
        }
    }

    fn wrong_loader(&mut self) {
        // Quilt runs mods of both
        let quilt = self.context.loader.as_deref() == Some("quilt");
        let forge = self.context.loader.as_deref() == Some("forge");
        let related = [
            "is a fabric mod",
            "is a quilt mod",
            "is for fabric",
            "brokenfile.fabric",
        ];
        for (i, line) in self.lines.iter().enumerate() {
            let foreign = [
                "is for forge",
                "is for minecraft forge",
                "brokenfile.minecraft_forge",
                "is for an older version of neoforge",
            ]
            .iter()
            .filter(|_| !forge)
            .chain(related.iter().filter(|_| !quilt))
            .any(|m| contains_ci(line, m))
                // Only about a file, not any sentence with these words
                && (contains_ci(line, ".jar") || contains_ci(line, "cannot be loaded"));
            if foreign && !is_warning(line) {
                let mods = jars(line);
                let command = self.list_mods();
                let name = mods.first().cloned().unwrap_or_else(|| "a file".into());
                self.add(
                    CrashCause::WrongLoader,
                    Confidence::High,
                    line,
                    format!("{name} is made for another mod loader"),
                    mods,
                    "replace it with the build for this loader, or remove it with `rml resman mods remove --file <jar>`",
                    command,
                );
            }
            // Fabric only warns about these and goes on
            if line.contains("non-fabric mod") {
                let mut mods = jars(line);
                for next in self.lines[i + 1..]
                    .iter()
                    .take_while(|l| l.trim_start().starts_with("- "))
                    .take(8)
                {
                    for jar in jars(next) {
                        add_mod(&mut mods, &jar);
                    }
                }
                let command = self.list_mods();
                self.add(
                    CrashCause::WrongLoader,
                    Confidence::Low,
                    line,
                    "Fabric skipped files that are not Fabric mods",
                    mods,
                    "if something is missing in game, get the Fabric builds of these mods",
                    command,
                );
            }
        }
    }

    /// The level of the message a line of a stack trace belongs to.
    fn in_warning(&self, at: usize) -> bool {
        self.lines[..=at]
            .iter()
            .rev()
            .take(60)
            .find(|l| l.starts_with('['))
            .is_some_and(|l| is_warning(l))
    }

    /// A class of another loader is absent: the mod was built for that loader.
    fn foreign_classes(&mut self) {
        let loader = self.context.loader.as_deref();
        // NeoForge for 1.20.1 still had the packages of Forge
        let old_neoforge = self.context.minecraft.as_deref() == Some("1.20.1");
        let missing = |line: &str, package: &str| {
            ["NoClassDefFoundError: ", "ClassNotFoundException: "]
                .iter()
                .filter_map(|m| after(line, m))
                .any(|class| class.replace('.', "/").starts_with(package))
        };
        for (package, belongs) in [
            ("net/minecraftforge/", "Forge"),
            ("net/neoforged/", "NeoForge"),
            ("net/fabricmc/", "Fabric"),
            ("org/quiltmc/", "Quilt"),
        ] {
            let native = match belongs {
                "Forge" => loader == Some("forge") || loader == Some("neoforge") && old_neoforge,
                "NeoForge" => loader == Some("neoforge"),
                "Quilt" => loader == Some("quilt"),
                _ => matches!(loader, Some("fabric" | "quilt")),
            };
            if native {
                continue;
            }
            let Some(at) = (0..self.lines.len()).find(|&i| {
                let line = self.lines[i];
                missing(line, package)
                    && !is_warning(line)
                    && !is_info(line)
                    && !line.contains("Error loading class")
                    && !self.in_warning(i)
            }) else {
                continue;
            };
            let trace = &self.lines[at.saturating_sub(10)..self.lines.len().min(at + 40)];
            let mut mods = suspected_mods(trace);
            for frame in trace.iter().filter(|l| l.trim_start().starts_with("at ")) {
                for jar in jars(frame) {
                    if !is_platform_jar(&jar) {
                        add_mod(&mut mods, &jar);
                    }
                }
            }
            let command = match mods.iter().find(|m| is_id(m)) {
                Some(id) => self.disable(id),
                None => self.list_mods(),
            };
            let (confidence, summary) = if loader.is_some() {
                (
                    Confidence::High,
                    format!("a mod made for {belongs} is running on another loader"),
                )
            } else {
                (
                    Confidence::Medium,
                    format!("a mod needs {belongs}, which is not what runs"),
                )
            };
            self.add(
                CrashCause::WrongLoader,
                confidence,
                self.lines[at],
                summary,
                mods,
                "replace the mod with its build for this loader, or disable it",
                command,
            );
            return;
        }
    }

    fn missing_classes(&mut self) {
        let Some(line) = self.lines.iter().copied().rfind(|l| {
            !is_warning(l)
                && [
                    "java.lang.NoClassDefFoundError",
                    "java.lang.ClassNotFoundException",
                    "java.lang.NoSuchMethodError",
                    "java.lang.NoSuchFieldError",
                    "java.lang.AbstractMethodError",
                ]
                .iter()
                .any(|m| l.contains(m))
        }) else {
            return;
        };
        let mods = self.suspected.to_vec();
        let (confidence, command) = match mods.first() {
            Some(id) => (Confidence::Medium, self.disable(id)),
            None => (Confidence::Medium, self.list_mods()),
        };
        self.add(
            CrashCause::MissingClass,
            confidence,
            line,
            "code expected something that is not there, usually a mod built for another version",
            mods,
            "update or disable the mod in the stack trace, and check that its dependencies have the right versions",
            command,
        );
    }

    fn graphics(&mut self) {
        let Some(line) = self.find(&[
            "GLFW error 65542",
            "GLFW error 65543",
            "does not appear to support OpenGL",
            "Failed to initialize GLFW",
            "Failed to create the GLFW window",
            "Failed to create window",
            "Pixel format not accelerated",
            "GLX: Failed to create context",
            "Couldn't set pixel format",
            "No OpenGL context",
            "Unable to initialize GLFW",
        ]) else {
            return;
        };
        self.add(
            CrashCause::Graphics,
            Confidence::High,
            line,
            "the game could not open an OpenGL window",
            Vec::new(),
            "update the graphics driver; check that the game runs on the right GPU and has a display, and that the GPU supports the OpenGL version of this game",
            None,
        );
    }

    fn archives(&mut self) {
        let Some(at) = self.lines.iter().position(|l| {
            !is_warning(l)
                && !is_info(l)
                && [
                    "zip end header not found",
                    "invalid loc header",
                    "invalid cen header",
                    "invalid or corrupt jarfile",
                    "error in opening zip file",
                    "zipexception: invalid",
                ]
                .iter()
                .any(|m| contains_ci(l, m))
        }) else {
            return;
        };
        let line = self.lines[at];
        // The file may be named before the exception or after its stack trace;
        // the nearest line wins
        let from = at.saturating_sub(3);
        let to = self.lines.len().min(at + 12);
        let mut near: Vec<usize> = (from..to)
            .filter(|&i| !self.lines[i].trim_start().starts_with("at "))
            .collect();
        near.sort_by_key(|&i| i.abs_diff(at));
        let named = near.into_iter().find_map(|i| {
            let jar = jars(self.lines[i])
                .into_iter()
                .find(|j| !is_platform_jar(j))?;
            Some((self.lines[i], jar))
        });
        let is_mod = named.as_ref().is_some_and(|(line, _)| {
            ["mods/", "mods\\", "load mod", "mod file"]
                .iter()
                .any(|m| contains_ci(line, m))
        });
        let repair = self
            .context
            .minecraft
            .as_deref()
            .filter(|v| {
                v.chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
            })
            .map(|v| format!("rml verify {v} --repair"));
        let (summary, fix, command) = match &named {
            Some((_, jar)) if is_mod => (
                format!("the mod file {jar} is damaged or incomplete"),
                "remove the file and install the mod again (`rml modrinth install`, or download it anew)",
                self.context.game_dir.as_ref().map(|dir| {
                    let file = dir.join("mods").join(jar);
                    format!(
                        "rml resman mods remove --file {}",
                        quote(&super::mask::mask(&file.to_string_lossy()))
                    )
                }),
            ),
            Some((line, jar))
                if ["libraries/", "libraries\\", "versions/", "versions\\"]
                    .iter()
                    .any(|m| line.contains(m)) =>
            {
                (
                    format!("the game file {jar} is damaged or incomplete"),
                    "repair the installation",
                    repair,
                )
            }
            _ => (
                "a jar or zip file is damaged or incomplete".to_string(),
                "download the file again if it is a mod; `rml verify --repair` repairs only game files and libraries",
                repair,
            ),
        };
        let mods = named.into_iter().map(|(_, jar)| jar).collect();
        self.add(
            CrashCause::CorruptArchive,
            Confidence::High,
            line,
            summary,
            mods,
            fix,
            command,
        );
    }

    fn worlds(&mut self) {
        let Some(line) = self.find(&[
            "Exception reading level.dat",
            "Exception loading level",
            "Failed to load level",
            "Failed to read level data",
            "Failed to load level.dat",
            "Failed to load world data",
            "Loading NBT data",
            "Not in GZIP format",
            "Couldn't load chunk",
            "Failed to load chunk",
            "is missing level data, skipping",
            "Chunk file at",
            "stream is truncated",
            "has truncated stream",
            "Failed to read chunk",
        ]) else {
            return;
        };
        let level = ["level", "NBT", "GZIP"].iter().any(|m| line.contains(m))
            && !line.contains("Chunk file at");
        let command = self
            .context
            .instance
            .as_ref()
            .map(|name| format!("rml resman worlds list --instance-name {}", quote(name)));
        self.add(
            CrashCause::CorruptWorld,
            if level {
                Confidence::High
            } else {
                Confidence::Medium
            },
            line,
            "world data cannot be read",
            Vec::new(),
            "keep a copy of the world, then restore an earlier backup (`rml resman worlds backups`, `rml resman worlds restore`)",
            command,
        );
    }

    fn authentication(&mut self) {
        let rejected = self.lines.iter().copied().find(|l| {
            [
                "Failed to verify username",
                "Invalid session",
                "disconnect.loginFailedInfo",
            ]
            .iter()
            .any(|m| l.contains(m))
        });
        let offline = self.lines.iter().copied().find(|l| {
            [
                "InvalidCredentialsException",
                "Failed to fetch user properties",
                "Failed to verify authentication",
                "Status: 401",
            ]
            .iter()
            .any(|m| l.contains(m))
        });
        let Some(line) = rejected.or(offline) else {
            return;
        };
        self.add(
            CrashCause::Authentication,
            if rejected.is_some() {
                Confidence::Medium
            } else {
                Confidence::Low
            },
            line,
            if rejected.is_some() {
                "a server rejected the account"
            } else {
                "the account could not be checked; offline play prints this too and it does not crash the game"
            },
            Vec::new(),
            "sign in again (`rml login ms login` or `rml login ely`) and play with that profile",
            Some("rml login ms refresh".into()),
        );
    }

    fn native(&mut self) {
        let Some(at) = self.lines.iter().position(|l| {
            l.contains("A fatal error has been detected by the Java Runtime Environment")
        }) else {
            return;
        };
        let rest = &self.lines[at..];
        let frame = rest
            .iter()
            .position(|l| l.contains("Problematic frame"))
            .and_then(|i| rest.get(i + 1))
            .copied();
        let line = frame.unwrap_or(self.lines[at]);
        if GRAPHICS_LIBRARIES.iter().any(|lib| line.contains(lib)) {
            self.add(
                CrashCause::Graphics,
                Confidence::High,
                line,
                "the graphics driver crashed",
                Vec::new(),
                "update or roll back the graphics driver; try without shaders and rendering mods",
                None,
            );
        }
        self.add(
            CrashCause::NativeCrash,
            Confidence::High,
            line,
            "Java itself crashed in native code",
            Vec::new(),
            "see the problematic frame in the hs_err file; update Java and drivers, and remove overlays or native mods",
            None,
        );
    }
}

pub(super) fn run(lines: &[&str], context: &CrashContext, suspected: &[String]) -> Vec<Finding> {
    let mut rules = Rules {
        lines,
        context,
        suspected,
        findings: Vec::new(),
    };
    rules.java_version();
    rules.jvm_options();
    rules.memory();
    rules.fabric_dependencies();
    rules.neoforge_dependencies();
    rules.duplicates();
    rules.wrong_loader();
    rules.foreign_classes();
    rules.mixins();
    rules.graphics();
    rules.archives();
    rules.worlds();
    rules.native();
    // A missing class is only a symptom when a cause above explains it
    if !rules.findings.iter().any(|f| {
        f.confidence == Confidence::High
            || f.cause == CrashCause::WrongLoader && f.confidence == Confidence::Medium
    }) {
        rules.missing_classes();
    }
    rules.authentication();
    rules.findings
}
