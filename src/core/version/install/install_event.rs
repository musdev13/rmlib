use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallStage {
    Resolve,
    Client,
    Libraries,
    Natives,
    Assets,
    Java,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InstallEvent {
    Stage {
        stage: InstallStage,
    },
    // Sent after every finished download of the stage, failed ones included
    Progress {
        stage: InstallStage,
        done: usize,
        total: usize,
        errors: usize,
    },
}
