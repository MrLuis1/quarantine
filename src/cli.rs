//! Command-line interface definition.

use clap::{Parser, Subcommand};

/// Clone, test and run third-party projects inside a disposable, isolated VM.
///
/// quarantine reduces what a malicious repository can reach (your files,
/// credentials, local network and sessions). It does not remove every risk.
#[derive(Debug, Parser)]
#[command(name = "quarantine", version, about, long_about)]
pub struct Cli {
    /// What to do.
    #[command(subcommand)]
    pub command: Command,
}

/// The available commands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Build the base VM every sandbox is cloned from (once; again after changing the config).
    Init {
        /// Delete and rebuild an existing base VM. Sandboxes are not affected.
        #[arg(long)]
        rebuild: bool,
    },
    /// List the base VM and every sandbox with its status.
    #[command(visible_alias = "ls")]
    List,
    /// Stop a sandbox; its data is kept.
    Stop {
        /// Sandbox name, as shown by `quarantine list`.
        name: String,
    },
    /// Delete a sandbox and everything inside it.
    Rm {
        /// Sandbox name, as shown by `quarantine list`.
        name: String,
        /// Do not ask for confirmation.
        #[arg(short, long)]
        yes: bool,
    },
}
