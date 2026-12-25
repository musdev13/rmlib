//! What only a server fails of, on top of the rules of the game.

use std::io;
use std::path::{Path, PathBuf};

use super::analyze::{
    Analysis, Confidence, CrashCause, CrashContext, Finding, analyze, clean, shorten,
};
use super::evidence::{CrashReport, find_evidence_with, read_evidence};
use super::mask::mask;

/// Lines after a failed plugin load in which its reason is looked for.
const REASON_LINES: usize = 8;

/// Whether a player wrote the text of the line, who could make up any error.
fn is_chat(line: &str) -> bool {
    ["]: <", "] <", "]: * ", "[Not Secure]", "System chat:"]
        .iter()
        .any(|mark| line.contains(mark))
}

fn finding(
    cause: CrashCause,
    confidence: Confidence,
    line: &str,
    summary: impl Into<String>,
    mods: Vec<String>,
    fix: impl Into<String>,
) -> Finding {
    Finding {
        cause,
        confidence,
        summary: mask(&summary.into()),
        evidence: shorten(line),
        mods,
        fix: fix.into(),
        command: None,
        source: None,
    }
}

fn first<'a>(lines: &[&'a str], markers: &[&str]) -> Option<&'a str> {
    lines
        .iter()
        .copied()
        .find(|line| markers.iter().any(|mark| line.contains(mark)))
}

/// The name of the jar in `Could not load 'plugins/name.jar'`.
fn plugin_file(line: &str) -> Option<&str> {
    let (_, rest) = line.split_once("Could not load ")?;
    let path = &rest[..rest.find(".jar")? + ".jar".len()];
    let name = path.rsplit(['/', '\\', '\'']).next()?;
    (name.len() > ".jar".len() && name.len() <= 100).then_some(name)
}

/// `Unknown/missing dependency plugins: [Vault]` or `Unknown dependency Vault`
fn dependency(line: &str) -> Option<String> {
    let rest = match line.split_once("dependency plugins: [") {
        Some((_, rest)) => rest.split(']').next()?,
        None => line
            .split_once("Unknown dependency ")?
            .1
            .split(['.', ' '])
            .next()?,
    };
    (!rest.is_empty() && rest.len() <= 100).then(|| rest.to_string())
}

fn plugins(lines: &[&str], found: &mut Vec<Finding>) {
    for (at, line) in lines.iter().enumerate() {
        if let Some(file) = plugin_file(line) {
            let next = &lines[at..lines.len().min(at + REASON_LINES)];
            let mods = vec![file.to_string()];
            let (cause, summary, fix, proof) =
                if let Some(proof) = first(next, &["UnknownDependencyException"]) {
                    let needed = dependency(proof).unwrap_or_else(|| "another plugin".into());
                    (
                        CrashCause::MissingDependency,
                        format!("plugin {file} needs {needed}, which is not installed"),
                        "install the plugin it needs, or remove this one",
                        proof,
                    )
                } else if let Some(proof) = first(next, &["Unsupported API version"]) {
                    (
                        CrashCause::IncompatibleMods,
                        format!("plugin {file} is made for a newer server version"),
                        "get the release of the plugin for this version, or remove it",
                        proof,
                    )
                } else {
                    (
                        CrashCause::BrokenPlugin,
                        format!("plugin {file} could not be loaded"),
                        "update the plugin, or remove it",
                        *line,
                    )
                };
            // The server goes on without it
            found.push(finding(
                cause,
                Confidence::Medium,
                proof,
                summary,
                mods,
                fix,
            ));
        }
        if let Some((_, rest)) = line.split_once("Error occurred while enabling ") {
            let name = rest.split(' ').next().unwrap_or_default();
            if !name.is_empty() && name.len() <= 100 {
                found.push(finding(
                    CrashCause::BrokenPlugin,
                    Confidence::Medium,
                    line,
                    format!("plugin {name} failed while it was turned on"),
                    vec![name.to_string()],
                    "update the plugin, or remove it",
                ));
            }
        }
        if line.contains("Ambiguous plugin name") {
            found.push(finding(
                CrashCause::DuplicateMods,
                Confidence::Medium,
                line,
                "a plugin is installed more than once",
                Vec::new(),
                "keep one file of the plugin and remove the others",
            ));
        }
    }
}

fn server_rules(lines: &[&str]) -> Vec<Finding> {
    let mut found = Vec::new();
    let bind = first(
        lines,
        &[
            "FAILED TO BIND TO PORT",
            "Perhaps a server is already running on that port",
            "is already in use: stop what uses it",
        ],
    );
    if let Some(line) = bind {
        let address = first(lines, &["Cannot assign requested address"]);
        found.push(finding(
            CrashCause::PortInUse,
            Confidence::High,
            address.unwrap_or(line),
            match address {
                Some(_) => "the server cannot listen on the address in server-ip",
                None => "another program already uses the port of the server",
            },
            Vec::new(),
            "stop what uses the port, or change server-port or server-ip in server.properties",
        ));
    } else if let Some(line) = first(lines, &["java.net.BindException: Address already in use"]) {
        found.push(finding(
            CrashCause::PortInUse,
            Confidence::Low,
            line,
            "a port is in use, maybe one that a plugin or mod opens",
            Vec::new(),
            "change the port in the settings of what opens it",
        ));
    }
    if let Some(line) = first(
        lines,
        &[
            "You need to agree to the EULA",
            "needs the Minecraft EULA to be accepted",
        ],
    ) {
        found.push(finding(
            CrashCause::Eula,
            Confidence::High,
            line,
            "the Minecraft EULA was not accepted",
            Vec::new(),
            "read the EULA and accept it for this server",
        ));
    }
    if let Some(line) = first(
        lines,
        &[
            "session.lock: already locked",
            "DirectoryLock$LockException",
            "is being accessed from another location",
            "is open in another program",
        ],
    ) {
        found.push(finding(
            CrashCause::SessionLock,
            Confidence::High,
            line,
            "another program has the world open",
            Vec::new(),
            "stop the other server or game that uses this world",
        ));
    }
    if let Some(line) = first(
        lines,
        &[
            "Unsupported Java detected",
            "requires running the server with Java",
        ],
    ) {
        found.push(finding(
            CrashCause::WrongJava,
            Confidence::High,
            line,
            "the server does not run on this Java version",
            Vec::new(),
            "",
        ));
    }
    plugins(lines, &mut found);
    found
}

/// The advice of the game's rules names commands for instances.
fn server_fix(cause: CrashCause) -> Option<&'static str> {
    Some(match cause {
        CrashCause::WrongJava => "choose a Java of the version it asks for in the server settings",
        CrashCause::OutOfMemory => "change the memory of the server in its settings",
        CrashCause::CorruptWorld => "keep a copy of the world, then restore an earlier backup",
        CrashCause::CorruptArchive => "replace the damaged file",
        CrashCause::DuplicateMods => "keep one file of each mod and remove the others",
        CrashCause::WrongLoader => "replace the file with its build for this server, or remove it",
        CrashCause::MissingDependency => "install what is missing, or remove what needs it",
        _ => return None,
    })
}

fn analyze_server(text: &str, context: &CrashContext) -> Analysis {
    let kept: Vec<&str> = text
        .lines()
        // Ended by whoever asked for it
        .filter(|line| !is_chat(line) && !line.contains("the server ended: by force"))
        .collect();
    let lines: Vec<&str> = kept.iter().map(|line| clean(line)).collect();
    let mut analysis = Analysis {
        findings: server_rules(&lines),
        ..Default::default()
    };
    analysis.merge(analyze(&kept.join("\n"), context));
    analysis
}

/// The last run of the server in `dir`, whose console is in `console`.
pub(crate) fn inspect_server(
    dir: &Path,
    console: PathBuf,
    context: &CrashContext,
) -> io::Result<CrashReport> {
    let (used, older) = find_evidence_with(dir, console);
    let mut report = CrashReport {
        older: older.into_iter().map(|e| e.path).collect(),
        ..Default::default()
    };
    for file in used {
        let mut found = analyze_server(&read_evidence(&file.path)?, context);
        for finding in &mut found.findings {
            finding.source = Some(file.path.clone());
        }
        report.analysis.merge(found);
        report.sources.push(file.path);
    }
    let findings = &mut report.analysis.findings;
    // A locked world is not a damaged one, and players do not sign in to a server
    let locked = findings.iter().any(|f| f.cause == CrashCause::SessionLock);
    findings.retain(|f| {
        f.cause != CrashCause::Authentication && !(locked && f.cause == CrashCause::CorruptWorld)
    });
    for finding in findings {
        finding.command = None;
        if let Some(fix) = server_fix(finding.cause) {
            finding.fix = fix.into();
        }
    }
    for line in &mut report.analysis.exceptions {
        *line = mask(line);
    }
    Ok(report)
}
