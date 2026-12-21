#[cfg(feature = "resman-mods")]
pub mod mods;
#[cfg(feature = "resman-resourcepacks")]
pub mod resourcepacks;
#[cfg(any(feature = "resman-mods", feature = "resman-resourcepacks"))]
mod toggle;
