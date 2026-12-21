use std::process::{Command, ExitStatus};

use crate::core::run::LaunchOptions;
use crate::core::run::build_command::build_argv;

pub(crate) fn resolve_java_executable<'a>(custom: Option<&'a str>, fallback: &'a str) -> &'a str {
    match custom {
        Some(p) if !p.is_empty() => p,
        _ => fallback,
    }
}

pub async fn run_client(opts: &LaunchOptions) -> Result<ExitStatus, String> {
    let opts = opts.clone();
    tokio::task::spawn_blocking(move || spawn_client(&opts)?.wait().map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}
pub fn spawn_client(opts: &LaunchOptions) -> Result<std::process::Child, String> {
    let argv = build_argv(opts, true)?;
    let norm_spawn_path = musutils::fs::expand(opts.spawn_dir());
    Command::new(&argv[0])
        .args(&argv[1..])
        .current_dir(&norm_spawn_path)
        .spawn()
        .map_err(|e| format!("failed to execute java process: {e}"))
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
