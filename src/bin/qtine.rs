//! `qtine`: short alias of `quarantine`, installed alongside it.
#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    quarantine::app::run("qtine")
}
