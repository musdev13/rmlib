//! Why a server crashed, from its logs and crash reports.

use super::core::ServerCore;
use super::error::ServerError;
use super::store::Servers;
use crate::extra::instances::crash::{CrashContext, CrashReport, inspect_server};

impl Servers {
    /// Analyses the last run of the server: its console, `logs/latest.log` and the
    /// crash reports. The first finding is the most likely cause, its `evidence` the
    /// line that shows it. Without a finding the cause is unknown. Changes nothing.
    pub fn crash_report(&self, name: &str) -> Result<CrashReport, ServerError> {
        let server = self.get(name)?;
        let loader = match self.core(name)?.core {
            ServerCore::Fabric => Some("fabric".into()),
            ServerCore::Quilt => Some("quilt".into()),
            ServerCore::NeoForge => Some("neoforge".into()),
            _ => None,
        };
        let context = CrashContext {
            instance: None,
            game_dir: Some(server.dir.clone()),
            minecraft: Some(server.config.version_id.clone()),
            loader,
        };
        inspect_server(&server.dir, server.console_log(), &context)
            .map_err(ServerError::io(&server.dir))
    }
}
