//! Which files of a game directory describe its last run.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::analyze::{Analysis, CrashContext, analyze};
use super::mask::mask;

const HEAD: u64 = 512 * 1024;
const TAIL: u64 = 4 * 1024 * 1024;
// When the start of the run is not known: how long before the last log line a
// report may have been written
const WINDOW: Duration = Duration::from_secs(120);
const SLACK: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EvidenceKind {
    CrashReport,
    /// `hs_err_pid*.log` of a crashed JVM.
    NativeCrash,
    /// `logs/rml-latest.log`
    LauncherLog,
    /// `logs/latest.log`
    GameLog,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Evidence {
    pub path: PathBuf,
    pub kind: EvidenceKind,
    pub modified: SystemTime,
}

/// What [`inspect`] looked at and found.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct CrashReport {
    /// The analysed files, the most telling first.
    pub sources: Vec<PathBuf>,
    /// The newest report of each kind that is older than the last run.
    pub older: Vec<PathBuf>,
    pub analysis: Analysis,
}

/// The start and the end of a large file, decoded with replacement characters.
pub fn read_evidence(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    let mut bytes = Vec::new();
    if metadata.len() <= HEAD + TAIL {
        file.take(HEAD + TAIL).read_to_end(&mut bytes)?;
    } else {
        (&mut file).take(HEAD).read_to_end(&mut bytes)?;
        bytes.extend_from_slice(b"\n[...]\n");
        file.seek(SeekFrom::End(-(TAIL as i64)))?;
        file.take(TAIL).read_to_end(&mut bytes)?;
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn evidence(path: PathBuf, kind: EvidenceKind) -> Option<Evidence> {
    // Never a pipe or a device: reading it could block
    let metadata = std::fs::metadata(&path).ok().filter(|m| m.is_file())?;
    Some(Evidence {
        modified: metadata.modified().ok()?,
        path,
        kind,
    })
}

fn newest(dir: &Path, kind: EvidenceKind, wanted: impl Fn(&str) -> bool) -> Option<Evidence> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_str().is_some_and(&wanted))
        .filter_map(|e| evidence(e.path(), kind))
        .max_by(|a, b| (a.modified, &a.path).cmp(&(b.modified, &b.path)))
}

/// When the run that wrote `log` started, as well as it can be told.
fn run_start(log: &Evidence) -> SystemTime {
    std::fs::metadata(&log.path)
        .and_then(|m| m.created())
        .ok()
        .filter(|created| *created <= log.modified)
        .unwrap_or_else(|| log.modified - WINDOW)
}

/// The files of the last run in `game_dir`, and newer-than-nothing reports of
/// earlier runs that were left out.
pub fn find_evidence(game_dir: &Path) -> (Vec<Evidence>, Vec<Evidence>) {
    find_evidence_with(game_dir, game_dir.join("logs").join("rml-latest.log"))
}

/// [`find_evidence`] with the output that rml kept in `launcher_log`.
pub(super) fn find_evidence_with(
    game_dir: &Path,
    launcher_log: PathBuf,
) -> (Vec<Evidence>, Vec<Evidence>) {
    let logs = game_dir.join("logs");
    let launcher = evidence(launcher_log, EvidenceKind::LauncherLog);
    let game = evidence(logs.join("latest.log"), EvidenceKind::GameLog);
    let reports = [
        newest(
            &game_dir.join("crash-reports"),
            EvidenceKind::CrashReport,
            |n| n.ends_with(".txt"),
        ),
        newest(game_dir, EvidenceKind::NativeCrash, |n| {
            n.starts_with("hs_err_pid") && n.ends_with(".log")
        }),
    ];
    // The log of the last run: rml's own, unless the game was started another way since
    let (main, other) = match (launcher, game) {
        (Some(rml), Some(game)) if game.modified > rml.modified + WINDOW => (Some(game), Some(rml)),
        (Some(rml), game) => (Some(rml), game),
        (None, game) => (game, None),
    };
    let Some(main) = main else {
        return (reports.into_iter().flatten().collect(), Vec::new());
    };
    let start = run_start(&main);
    let text = read_evidence(&main.path).unwrap_or_default();
    let current = |file: &Evidence| {
        let named = file
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| text.contains(n));
        named || file.modified + SLACK >= start
    };
    let mut used = Vec::new();
    let mut older = Vec::new();
    for report in reports.into_iter().flatten() {
        if current(&report) {
            used.push(report);
        } else {
            older.push(report);
        }
    }
    let other = other.filter(|o| current(o) && o.modified <= main.modified + WINDOW);
    used.push(main);
    used.extend(other);
    (used, older)
}

fn analyze_into(report: &mut CrashReport, path: &Path, context: &CrashContext) -> io::Result<()> {
    let mut found = analyze(&read_evidence(path)?, context);
    for finding in &mut found.findings {
        finding.source = Some(path.to_path_buf());
    }
    report.analysis.merge(found);
    report.sources.push(path.to_path_buf());
    Ok(())
}

/// Analyses one file.
pub fn inspect_file(path: &Path, context: &CrashContext) -> io::Result<CrashReport> {
    let mut report = CrashReport::default();
    analyze_into(&mut report, path, context)?;
    Ok(report)
}

/// Analyses the last run of `game_dir`. `sources` is empty if there is nothing to read.
pub fn inspect(game_dir: &Path, context: &CrashContext) -> io::Result<CrashReport> {
    let (used, older) = find_evidence(game_dir);
    let mut report = CrashReport {
        older: older.into_iter().map(|e| e.path).collect(),
        ..Default::default()
    };
    for file in used {
        analyze_into(&mut report, &file.path, context)?;
    }
    for line in &mut report.analysis.exceptions {
        *line = mask(line);
    }
    Ok(report)
}
