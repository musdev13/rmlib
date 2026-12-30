use crate::core::download::count_failures;
use crate::core::terminal::printable;
use crate::core::version::ErrorType;
use crate::core::version::install::{InstallEvent, InstallOptions, InstallStage};

pub async fn install(opts: &InstallOptions) -> Result<(), ErrorType> {
    install_with(opts, |_| {}).await
}

pub async fn install_with<F>(opts: &InstallOptions, on_event: F) -> Result<(), ErrorType>
where
    F: Fn(InstallEvent) + Send + Sync,
{
    on_event(InstallEvent::Stage {
        stage: InstallStage::Resolve,
    });
    let (version_id, json_text) = crate::core::version::install::resolve_version_data(
        opts.version_id.clone(),
        opts.json_path.clone(),
    )
    .await?;
    let (_, _, _, versions, libs, assets) =
        crate::core::version::install::resolve_installation_paths(
            opts.versions_path.clone(),
            opts.libs_path.clone(),
            opts.assets_path.clone(),
        )?;
    let _lock = crate::core::dir_lock::shared(&[&versions, &libs, &assets]).await;
    let version_path = crate::core::version::install::prepare_version_files(
        &versions,
        &libs,
        &assets,
        &version_id,
        &json_text,
        "",
    )?;
    let json: serde_json::Value = serde_json::from_str(&json_text)?;
    let mut failed_libraries = 0;
    let mut failed_assets = 0;
    if opts.iclient {
        on_event(InstallEvent::Stage {
            stage: InstallStage::Client,
        });
        crate::core::version::install::download_client_jar(
            &json,
            &version_path,
            &version_id,
            opts.soft,
        )
        .await?;
    }
    if opts.ilibs {
        on_event(InstallEvent::Stage {
            stage: InstallStage::Libraries,
        });
        let progress = |done, total, errors| {
            on_event(InstallEvent::Progress {
                stage: InstallStage::Libraries,
                done,
                total,
                errors,
            })
        };
        if let Err(errors) = crate::core::version::install::download_libraries_reporting(
            &json, &libs, "", opts.alibs, opts.soft, &progress,
        )
        .await
        {
            failed_libraries = count_failures(errors)?;
        }
        if failed_libraries == 0 {
            on_event(InstallEvent::Stage {
                stage: InstallStage::Natives,
            });
            crate::core::version::install::extract_version_natives(&json, &libs, &version_id)?;
        }
    }
    if opts.iassets {
        on_event(InstallEvent::Stage {
            stage: InstallStage::Assets,
        });
        let progress = |done, total, errors| {
            on_event(InstallEvent::Progress {
                stage: InstallStage::Assets,
                done,
                total,
                errors,
            })
        };
        if let Err(errors) = crate::core::version::install::process_assets_reporting(
            &json,
            &assets,
            opts.aassets,
            opts.soft,
            &progress,
        )
        .await
        {
            failed_assets = count_failures(errors)?.max(1);
        }
    }

    let mut java_error = None;
    if opts.ijava {
        let runtime_path = match &opts.runtime_path {
            Some(path) => Ok(musutils::fs::expand(path)),
            // Only the Java stage fails: the other paths may be given without a config
            None => crate::core::config::Paths::load()
                .map(|p| p.runtime_pathbuf())
                .map_err(|e| ErrorType::Java(format!("cannot read runtime_path: {e}"))),
        };
        let req = crate::core::java::required_java(&json);
        let result = match runtime_path {
            Ok(path) => {
                crate::core::java::install_java(&req, &path, opts.soft, opts.alibs, &on_event)
                    .await
                    .map(|_| ())
            }
            Err(e) => Err(e),
        };
        if let Err(e) = result {
            eprintln!(
                "{}: {}",
                musutils::types::Status::Err.as_colored_str(),
                printable(&e)
            );
            java_error = Some(e);
        }
    }

    if failed_libraries > 0 || failed_assets > 0 {
        return Err(ErrorType::Incomplete {
            libraries: failed_libraries,
            assets: failed_assets,
        });
    }
    // Java goes last and does not stop the install: the game files are useful with any Java
    match java_error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Like [`install_with`], but cancels in-flight work when the token is cancelled.
pub async fn install_with_cancel<F>(
    opts: &InstallOptions,
    cancellation: &crate::core::cancellation::CancellationToken,
    on_event: F,
) -> Result<(), ErrorType>
where
    F: Fn(InstallEvent) + Send + Sync,
{
    if cancellation.is_cancelled() {
        return Err(ErrorType::Cancelled);
    }
    tokio::select! {
        biased;
        _ = cancellation.cancelled() => Err(ErrorType::Cancelled),
        result = install_with(opts, on_event) => result,
    }
}
