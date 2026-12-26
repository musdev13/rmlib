//! Minecraft servers of one's own: each is a directory under `servers_path` with
//! its settings in `rml-server.json`. They run in a background process, [`host`],
//! which any number of clients can reach through [`Servers::status`] and
//! [`Servers::connect`].
//!
//! Nothing here prints. What is not `async` blocks.

mod addresses;
mod backup;
mod change;
mod client;
mod console;
mod content;
#[cfg(feature = "modrinth")]
mod content_plan;
mod control;
mod core;
mod datapacks;
mod diagnose;
mod error;
mod host;
mod icon;
mod install;
mod log_line;
#[cfg(feature = "modrinth")]
mod mrpack;
mod players;
mod process;
mod properties;
mod restart;
mod state;
mod store;

pub use addresses::{lan_addresses, public_ip};
pub use backup::{SAVE_TIMEOUT, ServerBackup};
pub use change::{ChangeWarning, ServerChange, VersionChange};
pub use client::{ConsoleLines, ServerClient};
#[cfg(feature = "modrinth")]
pub use content_plan::ContentReport;
pub use core::{CoreBuild, CoreChoice, ServerCore, core_builds, default_build};
pub use datapacks::Datapack;
pub use error::ServerError;
pub use host::host;
pub use icon::ServerIcon;
pub(crate) use install::java_in_use;
pub use install::{InstalledCore, ServerEvent};
#[cfg(feature = "modrinth")]
pub use mrpack::ServerPackImport;
pub use players::{PlayerAction, PlayerDone, PlayerEntry, PlayerList};
pub use properties::{Address, Properties, is_secret_property};
pub use restart::PendingRestart;
pub use state::{ServerState, ServerStatus};
pub use store::{Server, ServerConfig, Servers};

/// What has to be accepted before a server is started.
pub const EULA_URL: &str = "https://aka.ms/MinecraftEULA";
/// The memory of a server whose settings name none.
pub const DEFAULT_RAM: &str = "4G";
/// How long a server may take to save its world before it is worth asking whether
/// to end it by force.
pub const STOP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
