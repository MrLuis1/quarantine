//! `quarantine`: disposable, isolated VMs for running untrusted third-party projects.
#![forbid(unsafe_code)]

use clap::Parser;

/// Clone, test and run third-party projects inside a disposable, isolated VM.
///
/// quarantine reduces what a malicious repository can reach (your files,
/// credentials, local network and sessions). It does not remove every risk.
#[derive(Debug, Parser)]
#[command(name = "quarantine", version, about, long_about)]
struct Cli {}

fn main() {
    let _cli = Cli::parse();
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
