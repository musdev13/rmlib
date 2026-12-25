mod fetch_list;
mod install;

pub use fetch_list::fetch_list;
pub use install::install;
#[cfg(feature = "instances")]
pub(crate) use {
    super::neoforge_meta::{InstallerOutput, MAVEN_URL},
    install::install_loader,
};
