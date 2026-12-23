//! `quarantine`: disposable, isolated VMs for running untrusted third-party projects.
#![forbid(unsafe_code)]

use std::io;
use std::process::ExitCode;

use clap::Parser;
use quarantine::cli::{Cli, Command};
use quarantine::commands;
use quarantine::lima::Limactl;
use quarantine::ui::{TerminalPrompt, Ui};

fn main() -> ExitCode {
    let cli = Cli::parse();
    let ui = Ui::new();
    let engine = Limactl::default();
    let result = match cli.command {
        Command::Init { rebuild } => {
            commands::load_config().and_then(|config| commands::init(&engine, ui, &config, rebuild))
        }
        Command::List => commands::list(&engine, &mut io::stdout().lock()),
        Command::Stop { name } => commands::stop(&engine, &ui, &name),
        Command::Rm { name, yes } => commands::rm(&engine, &ui, &TerminalPrompt, &name, yes),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            ui.error(&err.to_string());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;
    use quarantine::cli::Cli;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
