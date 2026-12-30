mod dto;
mod error;
mod get_data;
mod get_profile;
mod login;
mod refresh;
mod store;
#[cfg(test)]
mod tests;
mod xbox;

pub use dto::{DeviceCode, McProfile, MsTokens};
pub use error::AuthError;
pub use get_data::{get_data, get_data_at};
pub use get_profile::get_profile;
pub use login::{login, login_at, poll_device_code, request_device_code};
pub use refresh::{refresh, refresh_at, refresh_tokens};
pub use store::{
    clear_tokens, clear_tokens_at, load_tokens, load_tokens_at, save_tokens, save_tokens_at,
    tokens_file, tokens_file_at,
};
