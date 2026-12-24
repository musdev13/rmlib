mod fetch_list;
mod install;

pub use fetch_list::{fetch_list, latest};
pub use install::install;

pub(crate) const META: super::fabric_meta::MetaLoader = super::fabric_meta::MetaLoader {
    dir: "quilt",
    title: "Quilt",
    api: "https://meta.quiltmc.org/v3",
};
