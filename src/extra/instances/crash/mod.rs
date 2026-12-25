//! Finding out why the game stopped: [`analyze`] reads log text, [`inspect`] picks
//! the files of the last run of a game directory.

mod analyze;
mod evidence;
mod mask;
mod rules;
#[cfg(feature = "server")]
mod server;

pub use analyze::{Analysis, Confidence, CrashCause, CrashContext, Finding, analyze};
pub use evidence::{
    CrashReport, Evidence, EvidenceKind, find_evidence, inspect, inspect_file, read_evidence,
};
pub use mask::mask;
#[cfg(feature = "server")]
pub(crate) use server::inspect_server;
