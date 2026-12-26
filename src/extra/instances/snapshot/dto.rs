use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapshotKind {
    Manual,
    /// Taken before a rollback or an upgrade; old ones are pruned.
    Auto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct SnapshotInfo {
    pub id: u64,
    /// Seconds since the Unix epoch.
    pub created: u64,
    pub kind: SnapshotKind,
    pub message: Option<String>,
    /// Stored files and links.
    pub files: usize,
    /// Total size of the files, shared between snapshots on disk.
    pub bytes: u64,
}

/// What a rollback does to one path, relative to the instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Add(String),
    Replace(String),
    Remove(String),
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct RollbackPlan {
    pub target: SnapshotInfo,
    pub changes: Vec<Change>,
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct RollbackReport {
    pub target: u64,
    /// The automatic snapshot of the state before; `None` if nothing differed.
    pub previous: Option<u64>,
    pub changes: Vec<Change>,
}

#[derive(Debug)]
#[non_exhaustive]
pub enum SnapshotEvent {
    /// An interrupted change was undone by restoring this snapshot.
    Recovered(u64),
    /// A symbolic link is stored as a link; what it points to is not saved.
    LinkNotFollowed(String),
    /// A path is about to be removed or written.
    Restoring(String),
    /// An old automatic snapshot was deleted.
    Pruned(u64),
}

/// The content of one path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Node {
    File {
        sha256: String,
        size: u64,
    },
    Link {
        link: String,
        #[serde(default)]
        dir: bool,
    },
}

/// Paths use `/` and are relative to the instance.
pub(super) type State = BTreeMap<String, Node>;

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Manifest {
    pub schema: u32,
    pub id: u64,
    pub created: u64,
    pub kind: SnapshotKind,
    #[serde(default)]
    pub message: Option<String>,
    /// Which paths the snapshot would hold, see [`super::scan::was_covered`].
    #[serde(default)]
    pub coverage: u32,
    pub files: State,
}

impl Manifest {
    pub fn paths(&self) -> Vec<String> {
        self.files.keys().cloned().collect()
    }

    pub fn info(&self) -> SnapshotInfo {
        SnapshotInfo {
            id: self.id,
            created: self.created,
            kind: self.kind,
            message: self.message.clone(),
            files: self.files.len(),
            bytes: self
                .files
                .values()
                .map(|node| match node {
                    Node::File { size, .. } => *size,
                    Node::Link { .. } => 0,
                })
                .sum(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Journal {
    /// The snapshot to restore if the change did not finish.
    pub before: u64,
}
