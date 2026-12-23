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
        Command::Init { rebuild } => commands::load_config().and_then(|config| {
            commands::init(
                &engine,
                ui,
                &config,
                &commands::HostSetup::detect(),
                rebuild,
            )
        }),
        Command::New {
            url,
            name,
            password_stdin,
            no_open,
        } => read_password_stdin(password_stdin).and_then(|password| {
            let options = commands::NewOptions {
                url,
                name,
                password,
                open: !no_open,
            };
            commands::new(&engine, ui, &TerminalPrompt, options)
        }),
        Command::Open { name } => commands::open(&engine, ui, &name),
        Command::Doctor { name } => quarantine::config::default_path_from_env()
            .map_err(commands::Error::from)
            .and_then(|path| {
                commands::doctor(
                    &engine,
                    &mut io::stdout().lock(),
                    &path,
                    commands::load_config(),
                    name.as_deref(),
                )
            }),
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

/// With `--password-stdin`, the first line of stdin (without its line break) is the password.
fn read_password_stdin(enabled: bool) -> commands::Result<commands::PasswordSource> {
    if !enabled {
        return Ok(commands::PasswordSource::Prompt);
    }
    let mut line = String::new();
    if io::stdin().read_line(&mut line)? == 0 {
        return Err(commands::Error::InvalidPassword(
            "--password-stdin was given but stdin is empty".to_owned(),
        ));
    }
    let password = line.strip_suffix('\n').unwrap_or(&line);
    let password = password.strip_suffix('\r').unwrap_or(password);
    Ok(commands::PasswordSource::Given(password.to_owned()))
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
