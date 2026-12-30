use std::io::Write;
use std::process::ExitStatus;

use crate::core::run::GameStream;
use crate::core::run::game_handle::{Output, spawn_client_to, spawn_client_with};
use crate::core::run::launch_files::load_launch;
use crate::core::run::log_config::prepare_log_config;
use crate::core::run::{LaunchExtras, LaunchOptions, build_argv_with};
use crate::core::terminal::sanitize;
use std::path::Path;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

// A process started by the game can hold the output open after the game is gone
const DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

pub(crate) fn resolve_java_executable<'a>(custom: Option<&'a str>, fallback: &'a str) -> &'a str {
    match custom {
        Some(p) if !p.is_empty() => p,
        _ => fallback,
    }
}

pub async fn run_client(opts: &LaunchOptions) -> Result<ExitStatus, String> {
    run_client_with(opts, &LaunchExtras::default()).await
}

/// [`run_client`] with [`LaunchExtras`].
// Not `println!`: a closed terminal must not stop the launcher while the game runs
pub async fn run_client_with(
    opts: &LaunchOptions,
    extras: &LaunchExtras,
) -> Result<ExitStatus, String> {
    prepare_log_config(opts).await?;
    let argv = build_argv_with(opts, extras, false)?;
    print_launch_info(opts, java_of(&argv, extras));
    let _ = writeln!(
        std::io::stdout(),
        "{}: preparing launch sequence...",
        musutils::types::Status::Task.as_colored_str()
    );
    let game = spawn_client_to(opts, extras, Output::Printed).await?;
    let status = game.wait().await?;
    let _ = tokio::time::timeout(DRAIN_TIMEOUT, game.next_line()).await;
    let _ = writeln!(
        std::io::stdout(),
        "{}: game exited with status: {}",
        musutils::types::Status::Ok.as_colored_str(),
        status
    );
    Ok(status)
}

/// Launches the client and writes captured stdout and stderr lines to `log_path`.
pub async fn run_client_to_log(
    opts: &LaunchOptions,
    log_path: &Path,
) -> Result<ExitStatus, String> {
    run_client_to_log_with(opts, &LaunchExtras::default(), log_path).await
}

/// [`run_client_to_log`] with [`LaunchExtras`].
pub async fn run_client_to_log_with(
    opts: &LaunchOptions,
    extras: &LaunchExtras,
    log_path: &Path,
) -> Result<ExitStatus, String> {
    let log_path = musutils::fs::expand(log_path);
    if let Some(parent) = log_path.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("could not create log directory: {e}"))?;
    }
    prepare_log_config(opts).await?;
    let argv = build_argv_with(opts, extras, false)?;
    print_launch_info(opts, java_of(&argv, extras));
    let game = spawn_client_with(opts, extras, true).await?;
    let mut log = match tokio::fs::File::create(&log_path).await {
        Ok(log) => log,
        Err(error) => {
            game.kill();
            let _ = game.wait().await;
            return Err(format!("could not create log file: {error}"));
        }
    };
    while let Some(line) = game.next_line().await {
        let stream = match line.stream {
            GameStream::Stdout => "stdout",
            GameStream::Stderr => "stderr",
        };
        if let Err(error) = log
            .write_all(format!("[{stream}] {}\n", line.text).as_bytes())
            .await
        {
            game.kill();
            let _ = game.wait().await;
            return Err(format!("could not write game log: {error}"));
        }
    }
    log.flush()
        .await
        .map_err(|e| format!("could not flush game log: {e}"))?;
    game.wait().await
}

// The wrapper stands before Java
fn java_of<'a>(argv: &'a [String], extras: &LaunchExtras) -> &'a str {
    let wrapper = extras.wrapper.as_deref().map_or(0, <[String]>::len);
    argv.get(wrapper).map_or("java", String::as_str)
}

fn print_launch_info(opts: &LaunchOptions, java: &str) {
    use musutils::types::Status;

    let mut out = std::io::stderr();
    let info = Status::Inf.as_colored_str();
    let _ = writeln!(
        out,
        "{}: launch configuration",
        Status::Task.as_colored_str()
    );
    // The values can come from a settings file made by somebody else
    let mut line = |name: &str, value: &str| {
        let _ = writeln!(out, "{info}: {name}: {}", sanitize(value));
    };
    let enabled = |on: bool| if on { "enabled" } else { "disabled" };
    line("Minecraft version", &opts.version_id);
    // The command was built from them, so they load
    if let Ok((paths, _)) = load_launch(opts, true) {
        // A JAR given directly is not named after a version
        let client_id = match &opts.client_jar {
            Some(_) => None,
            None => paths.client_jar.file_stem().and_then(|name| name.to_str()),
        };
        let client_id = client_id.unwrap_or(&opts.version_id);
        line("version metadata", &paths.version_json.to_string_lossy());
        line("client ID", client_id);
        line("client JAR", &paths.client_jar.to_string_lossy());
    }
    let profile = opts.profile_name.as_deref();
    line("profile", profile.unwrap_or("none (CLI/default values)"));
    let auth_source = if opts.ely {
        "Ely.by"
    } else if opts.profile_name.is_some() {
        "Microsoft profile"
    } else {
        "offline/custom"
    };
    line("authentication source", auth_source);
    line("player", &opts.username);
    line("UUID", &opts.uuid);
    line("XUID", &opts.xuid);
    line("access token", &token_preview(&opts.token));
    line("Ely.by", enabled(opts.ely));
    line("Betacraft fix", enabled(opts.betafix));
    line("RAM", &opts.ram_count);
    line("Java executable", java);
    let runtime = opts.runtime_path.as_deref();
    line("Java runtime directory", runtime.unwrap_or("system PATH"));
    line("versions", &opts.versions_path);
    line("assets", &opts.assets_path);
    line("libraries", &opts.libs_path);
    line("natives", &opts.native_path);
    line("game directory", &opts.game_path);
    line("launch working directory", opts.spawn_dir());
    for (name, version) in [
        ("Fabric Loader", &opts.fabric_version),
        ("Quilt Loader", &opts.quilt_version),
        ("NeoForge", &opts.neoforge_version),
        ("Forge", &opts.forge_version),
    ] {
        line(name, version.as_deref().unwrap_or("none"));
    }
    line("custom JVM arguments", &opts.custom_jvm_args.join(" "));
    line("custom game arguments", &opts.custom_game_args.join(" "));
}

fn token_preview(token: &str) -> String {
    let chars = token.chars().collect::<Vec<_>>();
    if chars.is_empty() {
        return "(empty)".into();
    }
    if chars.len() <= 12 {
        return "***".into();
    }
    format!(
        "{}...{}",
        chars[..6].iter().collect::<String>(),
        chars[chars.len() - 6..].iter().collect::<String>()
    )
}

#[cfg(test)]
mod tests {
    use super::{resolve_java_executable, token_preview};

    #[test]
    fn token_preview_never_prints_short_tokens_in_full() {
        assert_eq!(token_preview("short-secret"), "***");
        assert_eq!(
            token_preview("eyJ0eXAiOiJ...opaque...Ky15mg"),
            "eyJ0eX...Ky15mg"
        );
        assert_eq!(token_preview(""), "(empty)");
    }
    #[test]
    fn resolve_java_executable_none_returns_fallback() {
        assert_eq!(resolve_java_executable(None, "java"), "java");
    }

    #[test]
    fn resolve_java_executable_empty_returns_fallback() {
        assert_eq!(resolve_java_executable(Some(""), "java"), "java");
    }

    #[test]
    fn resolve_java_executable_some_returns_custom() {
        assert_eq!(
            resolve_java_executable(Some("/opt/jdk/bin/java"), "java"),
            "/opt/jdk/bin/java"
        );
    }
}
