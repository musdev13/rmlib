use crate::core::version;
use crate::core::version::ErrorType;
use crate::core::version::install::{InstallEvent, InstallOptions, InstallStage};

pub async fn install(opts: &InstallOptions) -> Result<(), ErrorType> {
    install_with(opts, |_| {}).await
}

/// `on_event` runs on the task awaiting this future, never concurrently
pub async fn install_with<F>(opts: &InstallOptions, on_event: F) -> Result<(), ErrorType>
where
    F: Fn(InstallEvent) + Send + Sync,
{
    let line = musutils::types::line::draw_colored('=', 35, musutils::color::Colors::Yellow);

    on_event(InstallEvent::Stage {
        stage: InstallStage::Resolve,
    });

    let (version_id, version_json_str) =
        version::install::resolve_version_data(opts.version_id.clone(), opts.json_path.clone())
            .await?;

    // println!("{}\n{}\n{}", line.clone(), version_json_str.clone(), line.clone());
    println!(
        "{}: version `{}` found!",
        musutils::types::Status::Ok.as_colored_str(),
        version_id
    );

    println!("{}", line.clone());

    let (
        _is_custom_versions_path,
        _is_custom_libs_path,
        _is_custom_assets_path,
        versions_path,
        libs_path,
        assets_path,
    ) = version::install::resolve_installation_paths(
        opts.versions_path.clone(),
        opts.libs_path.clone(),
        opts.assets_path.clone(),
    )?;

    let version_path = version::install::prepare_version_files(
        &versions_path,
        &libs_path,
        &assets_path,
        &version_id,
        &version_json_str,
        &line,
    )?;

    let version_json: serde_json::Value = serde_json::from_str(&version_json_str)?;

    let mut failed_libraries = 0;
    let mut failed_assets = 0;

    if opts.iclient {
        println!("{}", line.clone());
        on_event(InstallEvent::Stage {
            stage: InstallStage::Client,
        });
        version::install::download_client_jar(&version_json, &version_path, &version_id, opts.soft)
            .await?;
    }
    if opts.ilibs {
        println!("{}", line.clone());
        on_event(InstallEvent::Stage {
            stage: InstallStage::Libraries,
        });
        let on_progress = |done, total, errors| {
            on_event(InstallEvent::Progress {
                stage: InstallStage::Libraries,
                done,
                total,
                errors,
            })
        };
        if let Err(errors) = version::install::download_libraries_reporting(
            &version_json,
            &libs_path,
            &line,
            opts.alibs,
            opts.soft,
            &on_progress,
        )
        .await
        {
            failed_libraries = errors.len();
            eprintln!(
                "{}: libraries installation finished with {} error(s); rerun install to retry failed downloads",
                musutils::types::Status::Err.as_colored_str(),
                errors.len()
            );
        }
        println!("{}", line.clone());
        on_event(InstallEvent::Stage {
            stage: InstallStage::Natives,
        });
        version::install::extract_native_libraries(&libs_path);
    }
    if opts.iassets {
        println!("{}", line.clone());
        on_event(InstallEvent::Stage {
            stage: InstallStage::Assets,
        });
        let on_progress = |done, total, errors| {
            on_event(InstallEvent::Progress {
                stage: InstallStage::Assets,
                done,
                total,
                errors,
            })
        };
        if let Err(errors) = version::install::process_assets_reporting(
            &version_json,
            &assets_path,
            opts.aassets,
            opts.soft,
            &on_progress,
        )
        .await
        {
            // The list is empty when the asset index itself could not be read
            failed_assets = errors.len().max(1);
            eprintln!(
                "{}: assets installation finished with {} error(s); rerun install to retry failed downloads",
                musutils::types::Status::Err.as_colored_str(),
                failed_assets
            );
        }
    }

    let mut java_error = None;
    if opts.ijava {
        println!("{}", line.clone());
        let runtime_path = match &opts.runtime_path {
            Some(path) => Ok(musutils::fs::expand(path)),
            // Only the Java stage fails: the other paths may be given without a config
            None => crate::core::config::Paths::load()
                .map(|p| p.runtime_pathbuf())
                .map_err(|e| ErrorType::Java(format!("cannot read runtime_path: {e}"))),
        };
        let req = crate::core::java::required_java(&version_json);
        let result = match runtime_path {
            Ok(path) => {
                crate::core::java::install_java(&req, &path, opts.soft, opts.alibs, &on_event)
                    .await
                    .map(|_| ())
            }
            Err(e) => Err(e),
        };
        if let Err(e) = result {
            eprintln!("{}: {}", musutils::types::Status::Err.as_colored_str(), e);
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
