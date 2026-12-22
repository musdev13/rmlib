use crate::core::run::LaunchOptions;
use crate::core::run::assemble_command::assemble_argv;
use crate::core::run::run_client::resolve_java_executable;
use crate::core::run::{
    build_arguments, build_classpath, build_launch_context, load_version_data, prepare_paths,
    resolve_environment,
};

pub struct BuiltCommand {
    pub argv: Vec<String>,
}

fn build(opts: &LaunchOptions, logs: bool) -> Result<BuiltCommand, String> {
    let mut paths = prepare_paths(
        &opts.version_id,
        &opts.versions_path,
        &opts.assets_path,
        &opts.libs_path,
        &opts.native_path,
        &opts.game_path,
    )?;

    let fabric_version = opts.fabric_version.as_deref();
    let neoforge_version = opts.neoforge_version.as_deref();

    let version_data = load_version_data(
        &opts.version_id,
        fabric_version,
        neoforge_version,
        &paths,
        logs,
    )?;

    if !paths.client_jar.is_file()
        && let Some(id) = version_data.version_json["jar"].as_str()
    {
        if !crate::core::safe_name(id) {
            return Err("invalid jar id".into());
        }
        paths.client_jar = paths.versions.join(id).join(format!("{id}.jar"));
        if opts.native_path.is_empty() {
            paths.native = paths.libs.join("natives").join(id)
        }
    }
    let environment = resolve_environment();

    let classpath = build_classpath(
        &version_data.version_json,
        version_data.modloader_json.as_ref(),
        &paths,
        &version_data.loader_libs_path,
        &environment,
    )
    .map_err(|e| format!("invalid library metadata: {e}"))?;

    let context = build_launch_context(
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

    let arguments = build_arguments(
        &opts.ram_count,
        opts.ely,
        opts.betafix,
        neoforge_version,
        &paths,
        &version_data,
        &context,
        &classpath,
        &opts.custom_jvm_args,
        &opts.custom_game_args,
        logs,
    );

    let custom_java = opts
        .java_path
        .clone()
        .filter(|p| !p.is_empty())
        .or_else(|| {
            let dir = opts.runtime_path.as_deref()?;
            let req = crate::core::java::required_java(&version_data.version_json);
            // A system Java of the same version beats a blind `java` from PATH
            crate::core::java::find_java(&req.component, &musutils::fs::expand(dir))
                .or_else(|| crate::core::java::find_system_java(req.major))
                .map(|p| p.to_string_lossy().into_owned())
        });

    let mut argv = assemble_argv(&version_data.main_class, arguments, &context);
    if let Some(first) = argv.first_mut() {
        *first = resolve_java_executable(custom_java.as_deref(), first).to_string();
    }
    Ok(BuiltCommand { argv })
}

pub fn build_argv(opts: &LaunchOptions, logs: bool) -> Result<Vec<String>, String> {
    build(opts, logs).map(|c| c.argv)
}

pub fn build_command(opts: &LaunchOptions, logs: bool) -> Result<String, String> {
    build(opts, logs).map(|c| {
        c.argv
            .into_iter()
            .map(super::assemble_command::quote)
            .collect::<Vec<_>>()
            .join(" ")
    })
}
