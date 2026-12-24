mod fetch_list;
mod install;

pub use fetch_list::fetch_list;
pub use install::install;

pub(crate) const META: super::fabric_meta::MetaLoader = super::fabric_meta::MetaLoader {
    dir: "fabric",
    title: "Fabric",
    api: "https://meta.fabricmc.net/v2",
};
