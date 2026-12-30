mod fetch_list;
mod install;
mod profile;
mod steps;
#[cfg(test)]
mod tests;

pub use fetch_list::fetch_list;
pub use install::install;
#[cfg(feature = "instances")]
pub(crate) use {
    super::forge_meta::MAVEN_URL,
    install::{install_loader, lacks_files},
};
