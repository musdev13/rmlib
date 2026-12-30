//! What the player is doing, in their Discord profile. Nothing here fails or waits
//! because of Discord.

mod activity;
mod attention;
mod find;
mod game;
mod link;
mod log_tail;
mod players;
mod presence;
#[cfg(test)]
mod tests;

pub use activity::{Activity, Button, Picture};
pub use attention::{Foreground, idle};
pub use find::discord_is_open;
pub use game::{GameState, GameTracker};
pub use log_tail::LogTail;
pub use players::Players;
pub use presence::Presence;
