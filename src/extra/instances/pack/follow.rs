//! What names mods, resource packs and shaders by their files, and has to follow them.

use std::path::Path;

use super::dto::PackPlan;
use super::error::PackError;

#[cfg(any(
    feature = "resman-mods",
    feature = "resman-resourcepacks",
    feature = "resman-shaders"
))]
mod upgrade {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use super::*;
    #[cfg(feature = "resman-mods")]
    use crate::extra::instances::pack::dto::Source;
    #[cfg(feature = "resman-mods")]
    use crate::extra::instances::upgrade::lock;
    use crate::extra::instances::upgrade::{UpgradeError, UpgradeKind, references::References};
    #[cfg(feature = "resman-mods")]
    use crate::extra::resman::mods::ModLock;

    fn error(error: UpgradeError) -> PackError {
        PackError::Settings(error.to_string())
    }

    fn name_in(kind: UpgradeKind, path: &str) -> Option<&str> {
        let name = path.strip_prefix(kind.directory())?.strip_prefix('/')?;
        (!name.contains('/')).then_some(name)
    }

    pub(in super::super) struct Follow {
        references: Vec<References>,
        #[cfg(feature = "resman-mods")]
        lock: Option<ModLock>,
    }

    impl Follow {
        pub fn find(dir: &Path, plan: &PackPlan) -> Result<Self, PackError> {
            // The pack can have the options of a shader itself
            let placed: HashSet<PathBuf> = plan
                .actions
                .iter()
                .flat_map(|action| {
                    let removed = action.remove.iter().map(|(path, _)| path);
                    removed.chain(action.put.as_ref().map(|(path, _)| path))
                })
                .map(|path| dir.join(path))
                .collect();
            let mut references = Vec::new();
            for kind in [UpgradeKind::ResourcePacks, UpgradeKind::Shaders] {
                let renames = plan.updated.iter().filter_map(|update| {
                    Some((
                        name_in(kind, &update.file)?,
                        name_in(kind, &update.new_file)?,
                    ))
                });
                let folder = dir.join(kind.directory());
                let mut found = References::find(dir, &folder, kind, renames).map_err(error)?;
                found.leave(&placed);
                references.push(found);
            }
            Ok(Self {
                references,
                #[cfg(feature = "resman-mods")]
                // Nothing of a linked folder changes, and nothing is written through it
                lock: match dir.join("mods").is_symlink() {
                    true => None,
                    false => lock::read(&dir.join("mods"), UpgradeKind::Mods).map_err(error)?,
                },
            })
        }

        pub fn settings(&mut self) -> Result<(), PackError> {
            for references in self.references.drain(..) {
                references.update().map_err(error)?;
            }
            Ok(())
        }

        /// After the files are in their places.
        #[cfg_attr(not(feature = "resman-mods"), allow(unused_variables))]
        pub fn lock(&mut self, dir: &Path, plan: &PackPlan) -> Result<(), PackError> {
            #[cfg(feature = "resman-mods")]
            if let Some(lock) = self.lock.take() {
                let in_mods = |path| name_in(UpgradeKind::Mods, path);
                let mut files = Vec::new();
                for action in &plan.actions {
                    let mut old = action.remove.iter().filter_map(|(path, _)| in_mods(path));
                    let put = action.put.as_ref().and_then(|(path, source)| {
                        let sha1 = match source {
                            Source::Download(file) => &file.sha1,
                            Source::Archive { sha1, .. } | Source::Here { sha1, .. } => sha1,
                        };
                        Some((in_mods(path)?, sha1.as_str()))
                    });
                    files.push((old.next(), put));
                    files.extend(old.map(|old| (Some(old), None)));
                }
                lock::update(lock, &dir.join("mods"), files).map_err(error)?;
            }
            Ok(())
        }
    }
}

#[cfg(any(
    feature = "resman-mods",
    feature = "resman-resourcepacks",
    feature = "resman-shaders"
))]
pub(super) use upgrade::Follow;

#[cfg(not(any(
    feature = "resman-mods",
    feature = "resman-resourcepacks",
    feature = "resman-shaders"
)))]
pub(super) struct Follow;

#[cfg(not(any(
    feature = "resman-mods",
    feature = "resman-resourcepacks",
    feature = "resman-shaders"
)))]
impl Follow {
    pub fn find(_dir: &Path, _plan: &PackPlan) -> Result<Self, PackError> {
        Ok(Self)
    }

    pub fn settings(&mut self) -> Result<(), PackError> {
        Ok(())
    }

    pub fn lock(&mut self, _dir: &Path, _plan: &PackPlan) -> Result<(), PackError> {
        Ok(())
    }
}
