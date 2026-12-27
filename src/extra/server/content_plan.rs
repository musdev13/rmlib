//! Mods and plugins of a server from Modrinth, planned like those of an instance.

use std::path::PathBuf;

use super::content::{NewFile, content_interrupted, swap};
use super::error::ServerError;
use super::state::STATE_DIR;
use super::store::{Server, Servers};
use crate::extra::instances::{
    Site, UpgradeError, UpgradeEvent, UpgradeKind, UpgradePlan, channel_of, check_unchanged,
    install_plan, stage, upgrade_plan,
};
use crate::extra::modrinth::VersionType;
use crate::extra::modrinth::version::get_version;

const STAGING_PREFIX: &str = "content-";

/// What [`Servers::apply_content`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContentReport {
    pub upgraded: usize,
    pub added: usize,
    /// Where the replaced files are until the next change that replaces some;
    /// `None` if this one replaced none.
    pub replaced: Option<PathBuf>,
}

/// The kind and directory of what the core of the server loads.
fn content(server: &Server) -> Result<(UpgradeKind, &'static str), ServerError> {
    match server.content()?.map(|content| content.dir()) {
        Some("plugins") => Ok((UpgradeKind::Plugins, "plugins")),
        Some(dir) => Ok((UpgradeKind::Mods, dir)),
        None => Err(ServerError::NoContent(server.name.clone())),
    }
}

/// The loaders whose files the server takes.
fn loaders(server: &Server) -> Result<&'static [&'static str], ServerError> {
    let content = server.content()?;
    match content.map(|content| content.loaders()).unwrap_or_default() {
        [] => Err(ServerError::Refused(format!(
            "the loader of the mods of server '{}' is not known: choose it first",
            server.name
        ))),
        loaders => Ok(loaders),
    }
}

impl Servers {
    fn content_site(&self, name: &str, channel: VersionType) -> Result<Site, ServerError> {
        let server = self.get(name)?;
        let (kind, _) = content(&server)?;
        // Not to plan from files that are half swapped
        if content_interrupted(&server.dir) {
            drop(self.stopped(&server)?);
        }
        let loaders = loaders(&server)?;
        let version = server.config.version_id;
        Ok(Site::server(
            server.name,
            server.dir,
            kind,
            version,
            loaders,
            channel,
        )?)
    }

    /// Plans adding the Modrinth projects `project_ids` (IDs, not slugs) to the mods
    /// or plugins of a server, with the required dependencies that are missing, like
    /// [`crate::extra::instances::Instances::plan_mods_install`]. A project that
    /// does not run on servers is refused. Changes nothing but what
    /// [`Servers::recover_content`] does.
    pub async fn plan_content_install(
        &self,
        name: &str,
        project_ids: &[String],
        channel: VersionType,
    ) -> Result<UpgradePlan, ServerError> {
        let site = self.content_site(name, channel)?;
        let wanted = project_ids.iter().map(|id| (id.clone(), None)).collect();
        Ok(install_plan(site, wanted).await?)
    }

    /// Like [`Servers::plan_content_install`] for one project at the version
    /// `version_id`, which replaces an installed one, also by an older one.
    pub async fn plan_content_version_install(
        &self,
        name: &str,
        project_id: &str,
        version_id: &str,
    ) -> Result<UpgradePlan, ServerError> {
        let version = get_version(version_id).await?;
        let site = self.content_site(name, channel_of(&version))?;
        let wanted = vec![(project_id.to_string(), Some(version))];
        Ok(install_plan(site, wanted).await?)
    }

    /// Plans upgrading the mods or plugins of a server; `files` are names in that
    /// directory, with or without `.disabled`, and none means all.
    pub async fn plan_content_upgrade(
        &self,
        name: &str,
        files: &[String],
        channel: VersionType,
    ) -> Result<UpgradePlan, ServerError> {
        let site = self.content_site(name, channel)?;
        Ok(upgrade_plan(site, files).await?)
    }

    /// Applies a plan of this server, which has to be stopped: downloads and verifies
    /// every file, and only then changes the directory. A failure undoes all of it.
    /// Data folders of plugins and the mod lock file are not touched. A plan with
    /// problems is refused unless `ignore_problems` is set.
    pub async fn apply_content(
        &self,
        plan: &UpgradePlan,
        ignore_problems: bool,
        on_event: impl Fn(UpgradeEvent) + Send + Sync,
    ) -> Result<ContentReport, ServerError> {
        if !plan.problems.is_empty() && !ignore_problems {
            return Err(UpgradeError::Blocked(plan.problems.clone()).into());
        }
        let server = self.get(&plan.instance)?;
        let _stopped = self.stopped(&server)?;
        // Read again: it may have been changed before it was held
        let server = self.get(&plan.instance)?;
        let (kind, dir_name) = content(&server)?;
        let loaders = loaders(&server)?.join(", ");
        if plan.server.as_ref() != Some(&server.dir)
            || plan.kind != kind
            || plan.loader != loaders
            || plan.game_version != server.config.version_id
        {
            return Err(ServerError::Refused(format!(
                "the plan was not made for server '{}' as it is now",
                server.name
            )));
        }
        let dir = server.dir.join(dir_name);
        if dir.is_symlink() {
            return Err(UpgradeError::LinkedModsDir(dir).into());
        }
        let mut report = ContentReport {
            upgraded: plan.upgrades.len(),
            added: plan.added.len(),
            replaced: None,
        };
        if plan.is_empty() {
            return Ok(report);
        }
        let state = server.dir.join(STATE_DIR);
        // Downloads of a change that was killed
        for entry in std::fs::read_dir(&state).into_iter().flatten().flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with(STAGING_PREFIX) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
        let staging = tempfile::Builder::new()
            .prefix(STAGING_PREFIX)
            .tempdir_in(&state)
            .map_err(ServerError::io(&state))?;
        let staged = stage(plan, staging.path(), &on_event).await?;
        check_unchanged(&dir, plan)?;
        let old: Vec<String> = staged.iter().filter_map(|f| f.old.clone()).collect();
        let sha1s = plan
            .upgrades
            .iter()
            .map(|u| &u.download.sha1)
            .chain(plan.added.iter().map(|a| &a.download.sha1));
        let new: Vec<NewFile> = staged
            .into_iter()
            .zip(sha1s)
            .map(|(file, sha1)| NewFile {
                name: file.name,
                sha1: sha1.clone(),
                staged: file.staged,
            })
            .collect();
        report.replaced = swap(&server.dir, dir_name, &old, &new, &|name| {
            on_event(UpgradeEvent::Installing(name.to_string()))
        })?;
        Ok(report)
    }
}
