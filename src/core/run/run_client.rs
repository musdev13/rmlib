use std::process::ExitStatus;

use crate::core::run::GameStream;
use crate::core::run::LaunchOptions;
use crate::core::run::game_handle::spawn_client;
use std::path::Path;
use tokio::io::AsyncWriteExt;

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
    let game = spawn_client(opts, false).await?;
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

/// Launches the client and writes captured stdout and stderr lines to `log_path`.
pub async fn run_client_to_log(
    opts: &LaunchOptions,
    log_path: &Path,
) -> Result<ExitStatus, String> {
    if let Some(parent) = log_path.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("could not create log directory: {e}"))?;
    }
    let mut log = tokio::fs::File::create(log_path)
        .await
        .map_err(|e| format!("could not create log file: {e}"))?;
    let game = spawn_client(opts, true).await?;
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
