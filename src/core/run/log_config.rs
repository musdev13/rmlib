use crate::core::log4j::Protection;
use crate::core::run::launch_files::load_launch;
use crate::core::run::prepare_paths::LaunchPaths;
use crate::core::run::{LaunchOptions, VersionData};
use crate::core::version::install::{cached, sha1_file};

/// Downloads the file that closes Log4Shell in 1.7 to 1.16.5, unless it is there. Only
/// [`build_argv`](super::build_argv) and `build_command` need this call before them.
pub async fn prepare_log_config(opts: &LaunchOptions) -> Result<(), String> {
    let (paths, version) = load_launch(opts, true)?;
    let Some(Protection::File(config)) = Protection::of_launch(&version, &paths.libs) else {
        return Ok(());
    };
    let path = config.path(&paths.assets);
    if cached(&path, Some(config.sha1)).await {
        return Ok(());
    }
    let sha1 = Some(config.sha1.into());
    match crate::core::download::to_file(config.url.into(), path.clone(), sha1).await {
        // Another launch wrote it at the same time
        Err(_) if cached(&path, Some(config.sha1)).await => Ok(()),
        done => done.map_err(|e| format!("could not download the protection from Log4Shell: {e}")),
    }
}

/// [`prepare_log_config`] without the network.
#[cfg(feature = "instances")]
pub(crate) fn require_log_config(opts: &LaunchOptions) -> Result<(), String> {
    let (paths, version) = load_launch(opts, true)?;
    check_log_config(&version, &paths)
}

/// Log4j only warns about a file it cannot read, and the game would start unprotected.
pub(crate) fn check_log_config(version: &VersionData, paths: &LaunchPaths) -> Result<(), String> {
    let Some(Protection::File(config)) = Protection::of_launch(version, &paths.libs) else {
        return Ok(());
    };
    let file = config.path(&paths.assets);
    if sha1_file(&file).ok().as_deref() != Some(config.sha1) {
        return Err(format!(
            "{} is missing or damaged; without it this version is open to Log4Shell: start the version once with a network connection",
            file.display()
        ));
    }
    Ok(())
}
