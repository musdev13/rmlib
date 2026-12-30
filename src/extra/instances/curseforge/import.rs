use std::collections::BTreeMap;
use std::path::Path;

use super::download_error;
use super::manifest::open;
use super::resolve::{Resolved, resolve};
use crate::extra::curseforge::{BlockedFile, CurseForge, copy_checked};
use crate::extra::instances::mrpack::{discard_settings, pack_name, pack_settings};
use crate::extra::instances::pack::{Awaited, Place, write_curseforge_record};
use crate::extra::instances::preview::{ImportPreview, PreviewFile};
use crate::extra::instances::store::{Instances, PackInfo, one_loader, write_config};
use crate::extra::instances::{Instance, InstanceError, Skipped};
use crate::extra::modrinth::{install_pack, with_slashes};

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct CurseForgeImport {
    pub instance: Instance,
    /// Downloaded files and overrides.
    pub files: usize,
    /// The instance waits for these: see [`Instances::plan_pack_repair`].
    pub blocked: Vec<BlockedFile>,
    pub left_out: Vec<Skipped>,
}

fn left_out(resolved: &mut Resolved) -> Vec<Skipped> {
    let mut all = std::mem::take(&mut resolved.left_out);
    all.extend(resolved.gone.iter().map(Awaited::gone));
    all
}

impl Instances {
    /// What [`import_curseforge`](Self::import_curseforge) would make of `archive`.
    /// Downloads no files and writes nothing.
    pub async fn preview_curseforge(
        &self,
        client: &CurseForge,
        archive: &Path,
        downloads: Option<&Path>,
    ) -> Result<ImportPreview, InstanceError> {
        let (pack, wanted) = open(archive)?;
        let config = pack_settings(&pack.info)?;
        let mut resolved = resolve(client, &wanted, downloads).await?;
        let blocked = resolved.blocked.iter().map(|(_, file)| file);
        let mut files = BTreeMap::new();
        for packed in resolved.files.iter().chain(blocked) {
            let file = &packed.file;
            let preview = PreviewFile {
                path: file.path.clone(),
                size: file.size,
                download: !matches!(packed.place, Place::Here(_)),
                optional: file.optional,
            };
            files.insert(file.path.clone(), preview);
        }
        for entry in pack.overrides.iter().filter(|entry| !entry.dir) {
            let path = with_slashes(&entry.path);
            let preview = PreviewFile {
                path: path.clone(),
                size: Some(entry.size),
                download: false,
                optional: false,
            };
            files.insert(path, preview);
        }
        let mut preview = ImportPreview::new(
            pack_name(&pack.info, archive),
            config,
            files.into_values().collect(),
            left_out(&mut resolved),
        );
        preview.blocked = resolved.blocked.into_iter().map(|(file, _)| file).collect();
        Ok(preview)
    }

    /// Creates an instance from a modpack of CurseForge, named `name` or after the pack.
    /// Nothing is downloaded for a pack that cannot be installed, and a failure leaves no
    /// instance behind.
    ///
    /// Files that only a browser may download are taken from the folder `downloads`; the
    /// instance remembers the missing ones. Optional files are installed disabled.
    pub async fn import_curseforge(
        &self,
        client: &CurseForge,
        archive: &Path,
        name: Option<&str>,
        downloads: Option<&Path>,
        on_progress: impl Fn(usize, usize) + Send + Sync,
    ) -> Result<CurseForgeImport, InstanceError> {
        let (mut pack, wanted) = open(archive)?;
        let config = pack_settings(&pack.info)?;
        let name = name.map_or_else(|| pack_name(&pack.info, archive), str::to_string);
        // Checked first: a taken name must not cost a download
        self.check_free(&name)?;
        let info = PackInfo {
            name: pack.info.name.clone(),
            version: pack.info.version_id.clone(),
        };
        let mut resolved = resolve(client, &wanted, downloads).await?;
        let staging = self.staging(&name)?;
        let mut placed = 0;
        for packed in &resolved.files {
            let Place::Here(place) = &packed.place else {
                pack.files.push(packed.file.clone());
                continue;
            };
            let target = staging.path().join(&packed.file.path);
            let dir = target.parent().unwrap_or(staging.path());
            std::fs::create_dir_all(dir).map_err(InstanceError::io(dir))?;
            let temp = copy_checked(place, dir, &packed.file.sha1)?;
            temp.persist(&target)
                .map_err(|e| InstanceError::io(&target)(e.error))?;
            placed += 1;
        }
        let files = install_pack(pack, staging.path(), &client.policy(), &on_progress)
            .await
            .map_err(download_error::<InstanceError>)?;
        discard_settings(staging.path())?;
        let left_out = left_out(&mut resolved);
        let waits = resolved
            .blocked
            .iter()
            .map(|(file, _)| file.clone())
            .collect();
        let loader = one_loader(&config)?.map(|(loader, _)| loader);
        write_curseforge_record(archive, resolved, staging.path(), loader)?;
        write_config(staging.path(), &config, Some(&info))?;
        staging.commit()?;
        Ok(CurseForgeImport {
            instance: self.get(&name)?,
            files: files.len() + placed,
            blocked: waits,
            left_out,
        })
    }
}
