#![cfg(feature = "ffi")]

#[path = "../common/mod.rs"]
mod common;
mod helpers;

mod auth;
mod config;
#[cfg(feature = "ely")]
mod ely_skins;
#[cfg(feature = "forge")]
mod forge;
mod game;
mod java;
mod lib_info;
#[cfg(feature = "modrinth")]
mod modrinth;
#[cfg(feature = "neoforge")]
mod neoforge;
#[cfg(feature = "profiles")]
mod profiles;
#[cfg(feature = "quilt")]
mod quilt;
#[cfg(feature = "resman-mods")]
mod resman_mods;
#[cfg(feature = "resman-resourcepacks")]
mod resman_resourcepacks;
mod run;
mod types;
mod version;

#[cfg(feature = "resman-shaders")]
mod resman_shaders;
