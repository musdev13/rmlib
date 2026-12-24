//! Ely.by skin catalogue: browsing, uploading, editing and wearing skins.
//!
//! The site has no public API for this, so it can change without notice. Reading the
//! catalogue is anonymous; everything tied to an account needs an [`ElySession`].

pub mod browser;
mod catalog;
mod client;
mod dto;
mod error;
mod manage;
mod session;

pub use catalog::save_png;
pub use client::ElySkins;
pub use dto::*;
pub use error::ElySkinsError;
pub use manage::{MAX_SKIN_SIZE, png_dimensions};
pub use session::{
    ELY_COOKIE_ENV, ElySession, delete_session_at, load_session_at, resolve_session,
    save_session_at, session_path_at,
};
