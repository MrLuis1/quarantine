//! Typed errors of the VM engine gateway.

use std::io;
use std::path::PathBuf;

use super::name::{InstanceName, InvalidInstanceName};
use super::version::Version;

/// Result alias for [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong while talking to the VM engine.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The engine binary does not exist at the configured path or in `PATH`.
    #[error(
        "limactl was not found (looked for `{}`); install Lima {} or newer: https://lima-vm.io",
        binary.display(),
        super::version::MINIMUM_VERSION
    )]
    NotInstalled {
        /// Binary path or name that was tried.
        binary: PathBuf,
    },

    /// The engine binary exists but could not be executed.
    #[error("could not run `{command}`: {source}")]
    Spawn {
        /// Command line that was attempted.
        command: String,
        /// Underlying OS error.
        #[source]
        source: io::Error,
    },

    /// The installed engine is older than quarantine supports.
    #[error(
        "Lima {found} is not supported: quarantine needs Lima {minimum} or newer \
         (required for `networkOpts.hostLoopback`)"
    )]
    UnsupportedVersion {
        /// Version reported by the engine.
        found: Version,
        /// Minimum supported version.
        minimum: Version,
    },

    /// The engine printed a version string that could not be understood.
    #[error("could not parse a Lima version from {output:?}")]
    InvalidVersion {
        /// The text that failed to parse (trimmed).
        output: String,
    },

    /// The engine ran and exited unsuccessfully.
    #[error("`{command}` failed ({}): {stderr}", exit_description(*code))]
    CommandFailed {
        /// Command line that failed.
        command: String,
        /// Exit code, or `None` if killed by a signal.
        code: Option<i32>,
        /// The command's stderr, trimmed.
        stderr: String,
    },

    /// The engine printed output that is not the JSON quarantine expects.
    #[error("unexpected JSON from `{command}`: {source}")]
    InvalidJson {
        /// Command whose output failed to parse.
        command: String,
        /// Parser diagnosis.
        #[source]
        source: serde_json::Error,
    },

    /// No instance has the requested name.
    #[error("instance `{0}` not found")]
    InstanceNotFound(InstanceName),

    /// A string was rejected as an instance name.
    #[error(transparent)]
    InvalidName(#[from] InvalidInstanceName),

    /// A copy path the engine would misinterpret (empty, or a host path containing `:`).
    #[error("invalid copy path {path:?}: {reason}")]
    InvalidCopyPath {
        /// The offending path.
        path: String,
        /// Why it was rejected.
        reason: &'static str,
    },

    /// `exec` was called without a command.
    #[error("cannot run an empty command inside the VM")]
    EmptyCommand,

    /// A local I/O operation (temporary template file, child pipes) failed.
    #[error("{context}: {source}")]
    Io {
        /// What quarantine was doing.
        context: String,
        /// Underlying OS error.
        #[source]
        source: io::Error,
    },
}

fn exit_description(code: Option<i32>) -> String {
    code.map_or_else(
        || "killed by a signal".to_owned(),
        |c| format!("exit code {c}"),
    )
}
