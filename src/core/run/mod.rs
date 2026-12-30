mod assemble_command;
mod build_arguments;
mod build_classpath;
mod build_command;
mod build_launch_context;
mod check_rules;
mod game_handle;
#[cfg(all(windows, feature = "server"))]
pub(crate) use game_handle::CREATE_NO_WINDOW;
#[cfg(all(unix, feature = "instances"))]
pub(crate) use game_handle::descendants;
#[cfg(feature = "server")]
pub(crate) use game_handle::java_command;
#[cfg(all(test, windows, feature = "instances"))]
pub(crate) use game_handle::spawn_argv;
mod get_library_group_artifact;
mod launch_extras;
mod launch_files;
#[cfg(all(feature = "instances", feature = "neoforge"))]
pub(crate) use launch_files::NEOFORGE_JAR;
#[cfg(feature = "instances")]
pub(crate) use launch_files::given_version;
#[cfg(all(feature = "instances", feature = "forge"))]
pub(crate) use launch_files::{FORGE_JAR, forge_makes_client};
mod launch_options;
pub(crate) mod legacy_assets;
mod load_version_data;
mod log_config;
mod parse_argument_list;
mod prepare_paths;
mod replace_placeholders;
mod resolve_environment;
mod run_client;
mod split_args;
pub(crate) mod verify_libraries;

pub mod dto;

pub use assemble_command::{assemble_argv, assemble_command};
pub use build_arguments::{LaunchArguments, build_arguments};
pub use build_classpath::{ClasspathData, build_classpath};
pub use build_command::{build_argv, build_argv_with, build_command, build_command_with};
pub use build_launch_context::build_launch_context;
pub use check_rules::{check_rules, check_rules_with_features};
pub use game_handle::{GameHandle, GameLine, GameStream, spawn_client, spawn_client_with};
pub use get_library_group_artifact::get_library_group_artifact;
pub use launch_extras::{LaunchExtras, QuickPlay, Resolution, ServerAddress, is_env_name};
pub use launch_files::{LaunchFiles, launch_files, missing_libraries};
pub use launch_options::LaunchOptions;
pub use load_version_data::{
    VersionData, load_forge_version_data, load_quilt_version_data, load_version_data,
};
pub use log_config::prepare_log_config;
#[cfg(feature = "instances")]
pub(crate) use log_config::require_log_config;
pub use parse_argument_list::{parse_argument_list, parse_argument_list_with_features};
pub use prepare_paths::{LaunchPaths, prepare_paths};
pub use replace_placeholders::replace_placeholders;
pub use resolve_environment::{LaunchEnvironment, resolve_environment};
pub use run_client::{run_client, run_client_to_log, run_client_to_log_with, run_client_with};
pub use split_args::split_args;
pub use verify_libraries::verify_libraries;
