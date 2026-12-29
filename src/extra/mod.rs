#[cfg(any(feature = "modrinth", feature = "curseforge"))]
mod content;
#[cfg(feature = "curseforge")]
pub mod curseforge;
#[cfg(any(feature = "instances", feature = "resman-worlds"))]
mod dir_name;
#[cfg(feature = "discord")]
pub mod discord;
#[cfg(feature = "ely")]
pub mod ely;
#[cfg(feature = "fabric")]
pub mod fabric;
#[cfg(any(feature = "fabric", feature = "quilt", feature = "server"))]
// A server needs only a part of it
#[cfg_attr(not(any(feature = "fabric", feature = "quilt")), allow(dead_code))]
mod fabric_meta;
#[cfg(feature = "forge")]
pub mod forge;
#[cfg(any(feature = "forge", feature = "server"))]
mod forge_meta;
#[cfg(feature = "ingame")]
pub mod ingame;
#[cfg(any(feature = "neoforge", feature = "forge", feature = "server"))]
mod installer;
#[cfg(feature = "instances")]
pub mod instances;
#[cfg(all(windows, any(feature = "curseforge", feature = "instances")))]
mod known_folder;
#[cfg(feature = "modrinth")]
pub mod modrinth;
#[cfg(any(feature = "resman-servers", feature = "server"))]
// A server only reads with it
#[cfg_attr(not(feature = "resman-servers"), allow(dead_code))]
mod nbt;
#[cfg(feature = "neoforge")]
pub mod neoforge;
#[cfg(any(feature = "neoforge", feature = "server"))]
mod neoforge_meta;
#[cfg(feature = "profiles")]
pub mod profiles;
#[cfg(feature = "quilt")]
pub mod quilt;
#[cfg(feature = "resman")]
pub mod resman;
#[cfg(feature = "server")]
pub mod server;
