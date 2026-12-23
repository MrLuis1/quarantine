//! Where the configuration file lives.

use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::{Error, Result};

/// Default configuration path from explicit environment values.
///
/// `$XDG_CONFIG_HOME/quarantine/config.toml` when `XDG_CONFIG_HOME` is set to an absolute path
/// (an empty or relative value is ignored, as the XDG spec requires), otherwise
/// `$HOME/.config/quarantine/config.toml`.
///
/// # Errors
///
/// [`Error::NoHome`] when neither value is usable.
pub fn default_path(xdg_config_home: Option<&OsStr>, home: Option<&OsStr>) -> Result<PathBuf> {
    let xdg = xdg_config_home.map(Path::new).filter(|p| p.is_absolute());
    let base = match (xdg, home.filter(|h| !h.is_empty())) {
        (Some(xdg), _) => xdg.to_path_buf(),
        (None, Some(home)) => Path::new(home).join(".config"),
        (None, None) => return Err(Error::NoHome),
    };
    Ok(base.join("quarantine").join("config.toml"))
}

/// [`default_path`] using this process's `XDG_CONFIG_HOME` and `HOME`.
///
/// # Errors
///
/// [`Error::NoHome`] when neither variable is usable.
pub fn default_path_from_env() -> Result<PathBuf> {
    default_path(
        env::var_os("XDG_CONFIG_HOME").as_deref(),
        env::var_os("HOME").as_deref(),
    )
}
