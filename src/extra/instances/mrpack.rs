//! Making an instance out of a Modrinth modpack.

use std::path::Path;

use super::error::InstanceError;
use super::name::sanitize_name;
use super::store::{Instance, Instances, PackInfo, write_config};
use crate::extra::modrinth::{MrpackInfo, install_mrpack_without, read_mrpack_info};
use crate::extra::profiles::InstanceConfig;

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct PackImport {
    pub instance: Instance,
    /// Downloaded files and overrides.
    pub files: usize,
}

/// The settings the pack asks for, or why it cannot be installed.
pub(super) fn pack_settings(info: &MrpackInfo) -> Result<InstanceConfig, InstanceError> {
    let mut config = InstanceConfig::default();
    for (dependency, version) in &info.dependencies {
        match dependency.as_str() {
            "minecraft" => config.version_id = Some(version.clone()),
            "fabric-loader" if cfg!(feature = "fabric") => config.fabric = Some(version.clone()),
            "quilt-loader" if cfg!(feature = "quilt") => config.quilt = Some(version.clone()),
            "neoforge" if cfg!(feature = "neoforge") => config.neoforge = Some(version.clone()),
            "fabric-loader" | "quilt-loader" | "neoforge" => {
                return Err(InstanceError::UnsupportedLoader(format!(
                    "{dependency} is not in this build"
                )));
            }
            other => return Err(InstanceError::UnsupportedLoader(other.to_string())),
        }
    }
    let Some(minecraft) = &config.version_id else {
        return Err(InstanceError::Pack(
            "no minecraft version in dependencies".into(),
        ));
    };
    if let Some(loader) = &mut config.neoforge {
        name_neoforge(minecraft, loader);
    }
    Ok(config)
}

/// NeoForge releases for 1.20.1 carry the game version in their name.
pub(crate) fn name_neoforge(minecraft: &str, loader: &mut String) {
    if minecraft == "1.20.1" && loader.starts_with("47.") {
        *loader = format!("1.20.1-{loader}");
    }
}

impl Instances {
    /// Creates an instance from an `.mrpack`, named `name` or after the pack.
    /// Nothing is downloaded for a pack that cannot be installed, and a failure
    /// leaves no instance behind. The game itself is installed by `prepare`.
    pub async fn import_mrpack(
        &self,
        archive: &Path,
        name: Option<&str>,
        on_progress: impl Fn(usize, usize) + Send + Sync,
    ) -> Result<PackImport, InstanceError> {
        self.import_mrpack_without(archive, name, &[], on_progress)
            .await
    }

    /// [`import_mrpack`](Self::import_mrpack) without the optional files in `skip`.
    pub async fn import_mrpack_without(
        &self,
        archive: &Path,
        name: Option<&str>,
        skip: &[String],
        on_progress: impl Fn(usize, usize) + Send + Sync,
    ) -> Result<PackImport, InstanceError> {
        let info = read_mrpack_info(archive)?;
        let config = pack_settings(&info)?;
        let name = match name {
            Some(name) => name.to_string(),
            None if !info.name.trim().is_empty() => sanitize_name(&info.name),
            None => sanitize_name(&archive.file_stem().unwrap_or_default().to_string_lossy()),
        };
        let pack = PackInfo {
            name: info.name,
            version: info.version_id,
        };
        // Checked first: a taken name must not cost a download
        self.check_free(&name)?;
        for id in [
            &config.version_id,
            &config.fabric,
            &config.quilt,
            &config.neoforge,
        ]
        .into_iter()
        .flatten()
        {
            if !crate::core::safe_name(id) || id == ".." {
                return Err(InstanceError::Pack(format!("invalid version: {id:?}")));
            }
        }
        let staging = self.staging(&name)?;
        let files = install_mrpack_without(archive, staging.path(), skip, on_progress).await?;
        // The pack's own rml.json could name any Java and arguments: it is discarded
        let own = staging
            .path()
            .join(crate::extra::profiles::DEFAULT_INSTANCE_FILE);
        match std::fs::remove_file(&own) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(InstanceError::io(&own)(e));
            }
            _ => {}
        }
        super::pack::write_record(archive, skip, staging.path()).map_err(|e| match e {
            super::PackError::Modrinth(e) => e.into(),
            super::PackError::Instance(e) => e,
            e => InstanceError::Pack(e.to_string()),
        })?;
        write_config(staging.path(), &config, Some(&pack))?;
        staging.commit()?;
        Ok(PackImport {
            instance: self.get(&name)?,
            files: files.len(),
        })
    }
}
