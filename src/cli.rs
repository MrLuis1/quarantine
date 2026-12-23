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
    /// Create a sandbox from the base VM and clone a repository inside it.
    ///
    /// Asks for a sudo password unique to the sandbox, verifies its isolation before any
    /// third-party code enters it, and never installs dependencies.
    New {
        /// Repository URL; only https:// is accepted.
        url: String,
        /// Sandbox name (default: derived from the repository name).
        #[arg(long)]
        name: Option<String>,
        /// Read the sandbox password from the first line of stdin instead of prompting.
        #[arg(long)]
        password_stdin: bool,
        /// Do not open a shell when the sandbox is ready.
        #[arg(long)]
        no_open: bool,
    },
    /// Open a shell in a sandbox (starting it and re-checking its isolation first).
    Open {
        /// Sandbox name, as shown by `quarantine list`.
        name: String,
    },
    /// Diagnose Lima, the configuration and the isolation of every VM, or of one (changes nothing).
    Doctor {
        /// Check only this VM: a sandbox name or `base`.
        name: Option<String>,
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
