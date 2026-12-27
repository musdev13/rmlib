#[cfg(any(
    feature = "resman-mods",
    feature = "resman-resourcepacks",
    feature = "resman-shaders",
    feature = "resman-plugins"
))]
mod add;
#[cfg(any(
    feature = "resman-mods",
    feature = "resman-resourcepacks",
    feature = "resman-plugins"
))]
mod archive;
mod detect;
#[cfg(feature = "resman-mods")]
pub mod mods;
#[cfg(feature = "resman-plugins")]
pub mod plugins;
#[cfg(feature = "resman-resourcepacks")]
pub mod resourcepacks;
#[cfg(feature = "resman-screenshots")]
pub mod screenshots;
#[cfg(feature = "resman-servers")]
pub mod servers;
#[cfg(feature = "resman-shaders")]
pub mod shaders;
#[cfg(any(
    feature = "resman-mods",
    feature = "resman-resourcepacks",
    feature = "resman-plugins"
))]
mod toggle;
#[cfg(feature = "resman-worlds")]
pub mod worlds;

#[cfg(feature = "resman-worlds")]
pub(crate) use detect::world_root;
pub use detect::{FileKind, detect};
