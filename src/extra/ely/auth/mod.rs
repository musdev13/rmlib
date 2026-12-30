mod browser;
mod dto;
mod install_patch;
mod login;
#[cfg(feature = "profiles")]
pub(crate) mod refresh;

pub use browser::{
    ELY_CLIENT_ID, ElyDeviceCode, login_with_browser, login_with_browser_with_client_id,
};
pub use dto::AuthResult;
pub use install_patch::install_patch;
pub use login::{ElyAuthError, login, login_with_totp};
