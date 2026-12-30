//! Encryption of the files that hold logins.
//!
//! Windows does it with DPAPI, Linux with a key in the password store of the desktop.
//! Without such a store, and on other systems, they are saved open, for their owner only.

#[cfg(windows)]
pub(crate) mod dpapi;
mod file;
#[cfg(any(target_os = "linux", all(windows, feature = "ely"), test))]
pub(crate) mod gcm;
#[cfg(target_os = "linux")]
mod keyring;

#[cfg(all(test, feature = "ely"))]
pub(crate) use file::CLOSED;
pub use file::is_encrypted;
pub(crate) use file::{SecretError, read, remove, write};
