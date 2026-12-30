//! Ely.by skin catalogue: browsing, uploading, editing and wearing skins.
//!
//! The site has no public API for this, so it can change without notice. Reading the
//! catalogue is anonymous; everything tied to an account needs an [`ElySession`].

pub mod browser;
mod catalog;
mod client;
#[cfg(feature = "profiles")]
mod connect;
mod dto;
mod error;
mod manage;
mod session;

pub use catalog::save_png;
pub use client::ElySkins;
#[cfg(feature = "profiles")]
pub use connect::{SITE_LOGIN_URL, connect_site_at};
pub use dto::*;
pub use error::ElySkinsError;
pub use manage::{MAX_SKIN_SIZE, png_dimensions};
#[cfg(feature = "profiles")]
pub use session::link_site_at;
#[cfg(feature = "profiles")]
pub(crate) use session::unlink_profile_at;
pub use session::{
    ELY_COOKIE_ENV, ElySession, SiteAccounts, add_site_at, delete_session_at, forget_site_at,
    is_unnamed_site, load_session_at, name_current_site_at, remember_site_id_at, resolve_session,
    save_session_at, select_site_at, session_path_at, site_accounts_at, site_id_at,
    site_session_at,
};
