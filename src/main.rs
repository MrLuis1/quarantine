//! `quarantine`: disposable, isolated VMs for running untrusted third-party projects.
#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    quarantine::app::run("quarantine")
}
