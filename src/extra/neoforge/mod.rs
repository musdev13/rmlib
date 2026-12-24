mod fetch_list;
mod install;

pub use fetch_list::fetch_list;
pub use install::install;
#[cfg(feature = "instances")]
pub(crate) use install::{InstallerOutput, MAVEN_URL, install_loader};
