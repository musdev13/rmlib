use crate::core::run::assemble_command::assemble_argv;
use crate::core::run::build_arguments::build_arguments_with;
use crate::core::run::launch_files::load_launch;
use crate::core::run::log_config::check_log_config;
use crate::core::run::run_client::resolve_java_executable;
use crate::core::run::{LaunchExtras, LaunchOptions};
use crate::core::run::{build_classpath, build_launch_context, resolve_environment};

pub struct BuiltCommand {
    pub argv: Vec<String>,
    /// The client JAR of a game whose `options.txt` should ask for OpenGL.
    #[cfg(feature = "ingame")]
    pub(super) opengl_for: Option<std::path::PathBuf>,
    /// Why the menu is left out or differs from what was asked for.
    #[cfg(feature = "ingame")]
    menu_warning: Option<String>,
}

impl BuiltCommand {
    /// Tells on stderr what the command could not take along.
    pub(super) fn warn(&self) {
        #[cfg(feature = "ingame")]
        if let Some(warning) = &self.menu_warning {
            eprintln!(
                "{}: {warning}",
                musutils::types::Status::Warn.as_colored_str()
            );
        }
    }
}

pub(super) fn build(
    opts: &LaunchOptions,
    extras: &LaunchExtras,
    logs: bool,
) -> Result<BuiltCommand, String> {
    let (paths, version_data) = load_launch(opts, logs)?;
    check_log_config(&version_data, &paths)?;
    let environment = resolve_environment();

    let classpath = build_classpath(
        &version_data.version_json,
        version_data.modloader_json.as_ref(),
        &paths,
        &version_data.loader_libs_path,
        &environment,
    )
    .map_err(|e| format!("invalid library metadata: {e}"))?;

    let wrapper = extras.command_prefix()?;
    #[cfg(feature = "ingame")]
    let menu = &extras.menu;
    let extras = extras.resolve(&version_data)?;
    let mut context = build_launch_context(
        &opts.version_id,
        &opts.username,
        &opts.uuid,
        &opts.xuid,
        &opts.token,
        opts.ely,
        &version_data,
        &paths,
        &environment,
        &classpath,
    );

    for (key, value) in extras.placeholders {
        context.placeholders.insert(key.to_string(), value);
    }

    let custom_java = opts
        .java_path
        .clone()
        .filter(|p| !p.is_empty())
        .map(|p| {
            // A bare `java` is looked up in PATH
            if std::path::Path::new(&p).starts_with("~") {
                musutils::fs::expand(p).to_string_lossy().into_owned()
            } else {
                p
            }
        })
        .or_else(|| {
            let dir = opts.runtime_path.as_deref()?;
            let req = crate::core::java::required_java(&version_data.version_json);
            // A system Java of the same version beats a blind `java` from PATH
            crate::core::java::find_java(&req.component, &musutils::fs::expand(dir))
                .or_else(|| crate::core::java::find_system_java(req.major))
                .map(|p| p.to_string_lossy().into_owned())
        });

    #[cfg(feature = "ingame")]
    let (agent, menu_warning) = match menu.enabled {
        Some(true) => {
            let java = resolve_java_executable(custom_java.as_deref(), "java");
            let spawn_dir = musutils::fs::expand(opts.spawn_dir());
            let hotkey = menu.hotkey.as_deref();
            match crate::extra::ingame::argument(java, &spawn_dir, &paths.libs, hotkey) {
                Ok((agent, warning)) => (Some(agent), warning),
                Err(why) => (None, Some(format!("the in-game menu is left out: {why}"))),
            }
        }
        _ => (None, None),
    };
    #[cfg(not(feature = "ingame"))]
    let agent: Option<String> = None;

    let arguments = build_arguments_with(
        &opts.ram_count,
        opts.ely,
        opts.betafix,
        opts.neoforge_version.as_deref(),
        &paths,
        &version_data,
        &context,
        &classpath,
        &opts.custom_jvm_args,
        &opts.custom_game_args,
        &extras.features,
        &extras.game_args,
        agent.as_deref(),
        logs,
    );

    let mut argv = assemble_argv(&version_data.main_class, arguments, &context);
    if let Some(first) = argv.first_mut() {
        *first = resolve_java_executable(custom_java.as_deref(), first).to_string();
    }
    argv.splice(0..0, wrapper);
    Ok(BuiltCommand {
        argv,
        #[cfg(feature = "ingame")]
        opengl_for: (agent.is_some() && menu.opengl.unwrap_or(false)).then_some(paths.client_jar),
        #[cfg(feature = "ingame")]
        menu_warning,
    })
}

pub fn build_argv(opts: &LaunchOptions, logs: bool) -> Result<Vec<String>, String> {
    build_argv_with(opts, &LaunchExtras::default(), logs)
}

/// [`build_argv`] with quick play, window size and other [`LaunchExtras`].
pub fn build_argv_with(
    opts: &LaunchOptions,
    extras: &LaunchExtras,
    logs: bool,
) -> Result<Vec<String>, String> {
    build(opts, extras, logs).map(|c| c.argv)
}

pub fn build_command(opts: &LaunchOptions, logs: bool) -> Result<String, String> {
    build_command_with(opts, &LaunchExtras::default(), logs)
}

/// [`build_command`] with [`LaunchExtras`].
pub fn build_command_with(
    opts: &LaunchOptions,
    extras: &LaunchExtras,
    logs: bool,
) -> Result<String, String> {
    build(opts, extras, logs).map(|c| {
        c.warn();
        let env = extras.env.iter().map(|(name, value)| {
            format!("{name}={}", super::assemble_command::quote(value.clone()))
        });
        env.chain(c.argv.into_iter().map(super::assemble_command::quote))
            .collect::<Vec<_>>()
            .join(" ")
    })
}
