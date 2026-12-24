#[cfg(any(feature = "instances", feature = "resman-worlds"))]
mod dir_name;
#[cfg(feature = "ely")]
pub mod ely;
#[cfg(feature = "fabric")]
pub mod fabric;
#[cfg(feature = "instances")]
pub mod instances;
#[cfg(feature = "modrinth")]
pub mod modrinth;
#[cfg(feature = "neoforge")]
pub mod neoforge;
#[cfg(feature = "profiles")]
pub mod profiles;
#[cfg(feature = "resman")]
pub mod resman;
