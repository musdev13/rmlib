pub mod auth;
pub mod cancellation;
pub mod config;
pub(crate) mod dir_lock;
pub mod dir_size;
pub(crate) mod disk;
pub(crate) mod download;
pub mod icons;
pub mod java;
pub(crate) mod log4j;
#[cfg(any(feature = "instances", feature = "resman-worlds"))]
pub(crate) mod rename;
pub mod run;
pub mod secret;
pub(crate) mod terminal;
pub mod types;
pub mod version;

pub(crate) fn safe_name(s: &str) -> bool {
    !s.is_empty() && !s.contains(['/', '\\', ':', '\0']) && !s.ends_with(['.', ' '])
}
pub(crate) fn safe_relative(s: &str) -> bool {
    s.split('/').all(safe_name)
}
