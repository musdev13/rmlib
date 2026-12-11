use std::process::ExitStatus;

use crate::core::run::LaunchOptions;
use crate::core::run::build_command::build_argv;
use crate::core::run::game_handle::spawn_argv;

pub(crate) fn resolve_java_executable<'a>(custom: Option<&'a str>, fallback: &'a str) -> &'a str {
    match custom {
        Some(p) if !p.is_empty() => p,
        _ => fallback,
    }
}

pub async fn run_client(opts: &LaunchOptions) -> Result<ExitStatus, String> {
    println!(
        "{}: preparing launch sequence...",
        musutils::types::Status::Task.as_colored_str()
    );

    let argv = build_argv(opts, false)?;
    let norm_spawn_path = musutils::fs::expand(opts.spawn_dir());

    println!(
        "{}: spawn dir - {}",
        musutils::types::Status::Inf.as_colored_str(),
        norm_spawn_path.display()
    );

    println!(
        "{}: spawning java process...",
        musutils::types::Status::Task.as_colored_str()
    );

    let game = spawn_argv(&argv, &norm_spawn_path, false)?;

    println!(
        "{}: instance started successfully! Press Ctrl+C to exit.",
        musutils::types::Status::Ok.as_colored_str()
    );

    let status = game.wait().await?;
    println!(
        "{}: game exited with status: {}",
        musutils::types::Status::Ok.as_colored_str(),
        status
    );
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::resolve_java_executable;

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
