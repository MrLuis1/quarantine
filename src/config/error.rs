//! Typed configuration errors.

use std::io;
use std::path::{Path, PathBuf};

/// Result alias for [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong while finding, reading or validating the configuration.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The file exists but could not be read.
    #[error("could not read {}: {source}", path.display())]
    Read {
        /// Path of the configuration file.
        path: PathBuf,
        /// Underlying OS error.
        #[source]
        source: io::Error,
    },

    /// Invalid TOML, an unknown key, a wrong type or an invalid value.
    #[error("{}:{line}:{column}: {message}\n  {line} | {snippet}", path.display())]
    Parse {
        /// Path of the configuration file.
        path: PathBuf,
        /// 1-based line of the problem.
        line: usize,
        /// 1-based column of the problem.
        column: usize,
        /// What is wrong.
        message: String,
        /// The offending line, as written.
        snippet: String,
    },

    /// A value is valid TOML but outside the allowed range.
    #[error("{}: `{key} = {value}` {reason}", origin.display())]
    Invalid {
        /// Path of the configuration file (it may not exist when defaults are invalid).
        origin: PathBuf,
        /// Dotted key, e.g. `vm.cpus`.
        key: &'static str,
        /// The rejected value.
        value: String,
        /// Allowed range or rule.
        reason: String,
    },

    /// Neither `XDG_CONFIG_HOME` nor `HOME` is set, so the default path cannot be built.
    #[error("cannot locate the configuration: neither XDG_CONFIG_HOME nor HOME is set")]
    NoHome,

    /// The host limits (CPUs, memory) could not be read.
    #[error("could not read the host limits: {reason}")]
    HostLimits {
        /// What failed.
        reason: String,
    },
}

impl Error {
    pub(super) fn parse(path: &Path, source: &str, err: &toml::de::Error) -> Self {
        let offset = err.span().map_or(0, |span| span.start.min(source.len()));
        let before = source.get(..offset).unwrap_or_default();
        let line = before.matches('\n').count() + 1;
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        let column = before.get(line_start..).map_or(0, |s| s.chars().count()) + 1;
        let snippet = source
            .lines()
            .nth(line - 1)
            .unwrap_or_default()
            .trim_end()
            .to_owned();
        Self::Parse {
            path: path.to_path_buf(),
            line,
            column,
            message: err.message().trim().to_owned(),
            snippet,
        }
    }
}
