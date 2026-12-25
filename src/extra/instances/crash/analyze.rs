//! The analyser: a pure function from log text to findings.

use std::path::PathBuf;

use serde::Serialize;

use super::mask::mask;
use super::rules;

const EVIDENCE_CHARS: usize = 300;
const MAX_EXCEPTIONS: usize = 8;
const MAX_MODS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CrashCause {
    WrongJava,
    OutOfMemory,
    Killed,
    InvalidJvmOption,
    MissingDependency,
    IncompatibleMods,
    DuplicateMods,
    Mixin,
    WrongLoader,
    MissingClass,
    Graphics,
    CorruptArchive,
    CorruptWorld,
    Authentication,
    NativeCrash,
    /// Only of servers, as are the next three.
    PortInUse,
    Eula,
    SessionLock,
    BrokenPlugin,
}

impl CrashCause {
    pub fn title(&self) -> &'static str {
        match self {
            CrashCause::WrongJava => "wrong Java version",
            CrashCause::OutOfMemory => "out of memory",
            CrashCause::Killed => "the game process was killed",
            CrashCause::InvalidJvmOption => "invalid JVM option",
            CrashCause::MissingDependency => "missing mod dependency",
            CrashCause::IncompatibleMods => "incompatible mods",
            CrashCause::DuplicateMods => "duplicate mods",
            CrashCause::Mixin => "mixin failure",
            CrashCause::WrongLoader => "mod for another loader",
            CrashCause::MissingClass => "missing class or method",
            CrashCause::Graphics => "graphics failure",
            CrashCause::CorruptArchive => "damaged jar or zip file",
            CrashCause::CorruptWorld => "damaged world data",
            CrashCause::Authentication => "authentication problem",
            CrashCause::NativeCrash => "native JVM crash",
            CrashCause::PortInUse => "port in use",
            CrashCause::Eula => "EULA not accepted",
            CrashCause::SessionLock => "world already open",
            CrashCause::BrokenPlugin => "broken plugin",
        }
    }
}

/// How directly the text states the cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// A hint that may be unrelated to the failure.
    Low,
    Medium,
    /// The program that failed names this cause itself.
    High,
}

impl Confidence {
    pub fn as_str(&self) -> &'static str {
        match self {
            Confidence::Low => "low",
            Confidence::Medium => "medium",
            Confidence::High => "high",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Finding {
    pub cause: CrashCause,
    pub confidence: Confidence,
    pub summary: String,
    /// The log line the finding rests on, masked.
    pub evidence: String,
    /// Ids or file names of the mods that are named or suspected.
    pub mods: Vec<String>,
    pub fix: String,
    /// An rml command that carries out the fix or starts it.
    pub command: Option<String>,
    /// The file the evidence is in; `None` for [`analyze`].
    pub source: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Analysis {
    /// Most certain first. Empty when the cause is unknown.
    pub findings: Vec<Finding>,
    /// The key exception lines, masked.
    pub exceptions: Vec<String>,
    /// Mods named by stack traces or the crash report; not necessarily at fault.
    pub suspected_mods: Vec<String>,
}

impl Analysis {
    /// Nothing better than a hint was found.
    pub fn is_unknown(&self) -> bool {
        self.findings
            .iter()
            .all(|f| f.confidence == Confidence::Low)
    }

    pub(super) fn merge(&mut self, other: Analysis) {
        for finding in other.findings {
            let same = self.findings.iter_mut().find(|f| {
                f.cause == finding.cause
                    && (f.mods == finding.mods || f.mods.is_empty() || finding.mods.is_empty())
            });
            match same {
                Some(old) => {
                    if finding.confidence > old.confidence
                        || (old.mods.is_empty() && !finding.mods.is_empty())
                    {
                        *old = finding;
                    }
                }
                None => self.findings.push(finding),
            }
        }
        for line in other.exceptions {
            if self.exceptions.len() < MAX_EXCEPTIONS && !self.exceptions.contains(&line) {
                self.exceptions.push(line);
            }
        }
        for name in other.suspected_mods {
            if self.suspected_mods.len() < MAX_MODS && !self.suspected_mods.contains(&name) {
                self.suspected_mods.push(name);
            }
        }
        self.findings
            .sort_by_key(|f| std::cmp::Reverse(f.confidence));
    }
}

/// What is known about the game, for the suggested commands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct CrashContext {
    pub instance: Option<String>,
    pub game_dir: Option<PathBuf>,
    /// Minecraft version; taken from the log when absent.
    pub minecraft: Option<String>,
    /// `fabric`, `quilt` or `neoforge`; taken from the log when absent.
    pub loader: Option<String>,
}

pub(super) fn shorten(line: &str) -> String {
    let line = mask(line.trim());
    match line.char_indices().nth(EVIDENCE_CHARS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

/// Removes what rml and the game's XML layout put around a line.
pub(super) fn clean(line: &str) -> &str {
    let line = line.trim_end();
    let line = line
        .strip_prefix("[stdout] ")
        .or_else(|| line.strip_prefix("[stderr] "))
        .unwrap_or(line);
    let line = match line.find("<![CDATA[") {
        Some(at) => &line[at + "<![CDATA[".len()..],
        None => line,
    };
    line.split("]]>").next().unwrap_or(line)
}

fn is_exception(line: &str) -> bool {
    let line = line.trim_start();
    if line.starts_with("at ") {
        return false;
    }
    if line.starts_with("Caused by: ")
        || line.starts_with("Description: ")
        || line.starts_with("Exception in thread")
        || line.contains("/FATAL]")
    {
        return true;
    }
    // `java.lang.IllegalStateException: text`
    let head = line.split([':', ' ']).next().unwrap_or_default();
    head.contains('.') && (head.ends_with("Exception") || head.ends_with("Error"))
}

fn exceptions(lines: &[&str]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in lines
        .iter()
        .filter(|l| is_exception(l) && !rules::is_warning(l))
    {
        let line = shorten(line);
        if !found.contains(&line) {
            found.push(line);
        }
    }
    // The first ones tell what failed, the last ones why
    if found.len() > MAX_EXCEPTIONS {
        found.drain(MAX_EXCEPTIONS / 2..found.len() - MAX_EXCEPTIONS / 2);
    }
    found
}

/// Removes the `§x` colour codes of the game's messages.
fn without_colours(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('§') {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out.into()
}

/// Reads the text of a log, a crash report or an `hs_err` file.
pub fn analyze(text: &str, context: &CrashContext) -> Analysis {
    let text = without_colours(text);
    let lines: Vec<&str> = text.lines().map(clean).collect();
    let mut context = context.clone();
    rules::detect_game(&lines, &mut context);
    let mut suspected = rules::suspected_mods(&lines);
    suspected.truncate(MAX_MODS);
    let mut analysis = Analysis {
        findings: Vec::new(),
        exceptions: exceptions(&lines),
        suspected_mods: suspected,
    };
    let findings = rules::run(&lines, &context, &analysis.suspected_mods);
    analysis.merge(Analysis {
        findings,
        ..Default::default()
    });
    analysis
}
