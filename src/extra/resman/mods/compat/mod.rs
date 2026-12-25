//! Whether mods accept the versions of each other, by what is written in their files.
//! The rules are those of the loaders; what cannot be read or found is not reported.

mod conflicts;
mod fabric;
mod maven;
mod metadata;

pub(crate) use conflicts::{ModFile, conflicts};

#[cfg(test)]
mod tests;
