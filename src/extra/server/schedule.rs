//! Backups that the background process makes on its own, see
//! [`super::ServerConfig::backup_every_hours`].

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::backup::SAVE_TIMEOUT;
use super::control::Host;
use super::state::ServerState;
use super::store::{Server, ServerConfig};
use super::{ServerCore, store};
use crate::extra::resman::worlds::BackupReason;

pub(super) const HOUR: Duration = Duration::from_secs(3600);
/// How often the settings are looked at.
pub(super) const TICK: Duration = Duration::from_secs(30);
const KEEP: u32 = 5;

fn config(server: &Server) -> Option<ServerConfig> {
    let object = store::read_object(&server.dir).ok()?;
    serde_json::from_value(object.into()).ok()
}

/// Runs until it is aborted. `hour` is how long an hour of the settings takes.
pub(super) async fn run(host: Arc<Host>, server: Server, hour: Duration, tick: Duration) {
    let (worlds, world) = host.world.clone();
    // Counts across restarts
    let newest = tokio::task::spawn_blocking(move || {
        let backups = worlds.backups(&world).ok()?;
        let own = backups.iter().find(|b| b.reason == BackupReason::Scheduled);
        own.map(|b| b.created)
    });
    let mut last: Option<SystemTime> = newest.await.ok().flatten();
    let mut told = false;
    let say = |text: String| {
        host.update(|inner| inner.console.push(format!("[rml] {text}")));
    };
    loop {
        tokio::time::sleep(tick).await;
        let Some(config) = config(&server) else {
            continue;
        };
        let Some(hours) = config.backup_every_hours.filter(|h| *h > 0) else {
            continue;
        };
        let (state, core) = {
            let inner = host.lock();
            (inner.status.state, inner.status.core)
        };
        if state != ServerState::Running {
            continue;
        }
        if core == ServerCore::Folia {
            if !told {
                say("no scheduled backups: Folia cannot save its world when asked to".into());
                told = true;
            }
            continue;
        }
        let interval = hour.saturating_mul(hours);
        if last.is_some_and(|at| at.elapsed().is_ok_and(|past| past < interval)) {
            continue;
        }
        // Also after a failure, which is tried again an interval later
        last = Some(SystemTime::now());
        let keep = config.backup_every_keep.unwrap_or(KEEP);
        match host.scheduled_backup(keep, SAVE_TIMEOUT).await {
            Ok(Some(made)) => say(format!("scheduled backup {} made", made.backup.id)),
            Ok(None) => last = None,
            Err(e) => say(format!("scheduled backup failed: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc;

    use super::super::console::Console;
    use super::super::{Properties, ServerStatus, Servers};
    use super::*;
    use crate::extra::resman::worlds::BackupOptions;

    #[tokio::test]
    async fn backups_are_made_and_rotate_their_own() {
        let temp = tempfile::tempdir().unwrap();
        let servers = Servers::at(temp.path().join("servers"));
        let mut config = ServerConfig::new("1.21.1");
        config.backup_every_hours = Some(1);
        config.backup_every_keep = Some(2);
        let server = servers
            .create("my", &config, &Properties::new_server())
            .unwrap();
        std::fs::create_dir(server.dir.join("world")).unwrap();
        std::fs::write(server.dir.join("world/level.dat"), "x").unwrap();
        let worlds = server.worlds();
        worlds.backup("world", &BackupOptions::default()).unwrap();

        let (orders, _queue) = mpsc::channel(1);
        let status = ServerStatus {
            state: ServerState::Running,
            ..Default::default()
        };
        let console = Console::open(&server.dir).unwrap();
        let world = (server.worlds(), "world".to_string());
        let host = Arc::new(Host::new(status, console, orders, world, true).unwrap());
        // Stands in for the server
        let (input, mut commands) = mpsc::channel::<String>(8);
        host.lock().input = Some(input);
        let java = Arc::clone(&host);
        tokio::spawn(async move {
            while let Some(command) = commands.recv().await {
                let said = match command.contains("save-off") {
                    true => vec!["Automatic saving is now disabled", "Saved the game"],
                    false => vec!["Automatic saving is now enabled"],
                };
                for line in said {
                    let line = format!("[12:00:00] [Server thread/INFO]: {line}");
                    java.update(|inner| inner.console.push(line));
                }
            }
        });
        let hour = Duration::from_millis(100);
        let task = tokio::spawn(run(Arc::clone(&host), server.clone(), hour, hour / 4));
        let count = |reason| {
            let backups = worlds.backups("world").unwrap();
            backups.iter().filter(|b| b.reason == reason).count()
        };
        let made = || {
            let lines = host.lock().console.after(0).lines;
            let made = lines.iter().filter(|l| l.ends_with(" made"));
            made.count()
        };
        for _ in 0..600 {
            if made() >= 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        task.abort();
        assert!(made() >= 3);
        let _ = task.await;
        assert!((1..=3).contains(&count(BackupReason::Scheduled)));
        assert_eq!(count(BackupReason::Manual), 1);
    }
}
