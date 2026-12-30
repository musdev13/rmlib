//! Whether mods accept the versions of each other, by what is written in their files.
//! The rules are those of the loaders; what cannot be read or found is not reported.

mod conflicts;
mod fabric;
mod maven;
mod metadata;
mod repeated;

pub(crate) use conflicts::{ModFile, conflicts};
#[cfg_attr(not(feature = "curseforge"), allow(unused_imports))]
pub(crate) use repeated::{mod_ids, repeated};

#[cfg(test)]
mod tests;
