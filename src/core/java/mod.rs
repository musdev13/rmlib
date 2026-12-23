mod find_java;
mod install_java;
mod java_requirement;
mod java_source;
mod manager;
mod mojang;
mod runtime_dir;
mod system_java;
mod temurin;

tokio::task_local! {
    /// Set where stdout belongs to someone else: progress goes to stderr.
    pub(crate) static REPORT_TO_STDERR: ();
}

fn report(line: String) {
    if REPORT_TO_STDERR.try_with(|_| ()).is_ok() {
        eprintln!("{line}");
    } else {
        println!("{line}");
    }
}

pub use find_java::find_java;
pub use install_java::install_java;
pub use java_requirement::{JavaRequirement, required_java};
pub use java_source::JavaProvider;
pub use manager::{
    JavaInstall, JavaInstallResult, JavaKind, JavaVerification, JavaVersionInstallResult,
    available_java, component_for_major, install_java_for_version, install_java_runtime,
    install_java_runtime_with_provider, remove_java, remove_java_runtime, resolve_java,
    verify_java, verify_java_with_provider,
};
pub use system_java::find_system_java;
pub use system_java::{SystemJava, list_system_java};
