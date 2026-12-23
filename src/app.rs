//! Program entry shared by the `quarantine` binary and its short alias `qtine`.

use std::io;
use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches};

use crate::cli::{Cli, Command};
use crate::commands;
use crate::lima::Limactl;
use crate::ui::{TerminalPrompt, Ui};

/// Parses the command line and runs the command. `bin_name` is how the program was installed
/// (`quarantine` or its short alias `qtine`), shown in usage and help.
pub fn run(bin_name: &'static str) -> ExitCode {
    let matches = Cli::command().bin_name(bin_name).get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(err) => err.exit(),
    };
    let ui = Ui::new();
    let engine = Limactl::default();
    let result = match cli.command {
        Command::Init { rebuild } => commands::load_config()
            .and_then(|config| commands::init(&engine, ui, &config, &host_setup(&config), rebuild)),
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
        Command::Doctor { name } => crate::config::default_path_from_env()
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

/// What the host offers for the personal setup; the Neovim checksums are fetched only when
/// `personal.neovim` asks for Neovim.
fn host_setup(config: &crate::config::Config) -> commands::HostSetup {
    let host = commands::HostSetup::detect();
    if config.personal.neovim {
        host.with_nvim_checksums()
    } else {
        host
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use crate::cli::Cli;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
