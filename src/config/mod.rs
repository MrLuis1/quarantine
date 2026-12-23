//! User configuration: `~/.config/quarantine/config.toml`.
//!
//! The file is optional; without it every value takes its default. Parsing is strict: unknown keys,
//! wrong types and invalid values are errors that name the file, the line and the offending text,
//! never silently ignored.
//!
//! The isolation guarantees (no host mounts, no SSH agent forwarding, host loopback blocked, …) are
//! deliberately **not representable** here: there is no field that could turn them off.

mod error;
mod host;
mod path;

use std::fs;
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

use serde::Deserialize;

pub use error::{Error, Result};
pub use host::HostLimits;
pub use path::{default_path, default_path_from_env};

/// Minimum number of virtual CPUs.
pub const MIN_CPUS: u32 = 1;
/// Minimum memory in GiB; less than this cannot run typical project tooling.
pub const MIN_MEMORY_GIB: u32 = 2;
/// Minimum disk size in GiB.
pub const MIN_DISK_GIB: u32 = 10;
/// Maximum disk size in GiB.
pub const MAX_DISK_GIB: u32 = 500;

/// The whole configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// Resources of every VM.
    pub vm: VmConfig,
    /// Guest networking.
    pub network: NetworkConfig,
    /// Tools installed in the base VM.
    pub tools: ToolsConfig,
    /// Optional personal setup copied from the host; everything is off by default.
    pub personal: PersonalConfig,
}

/// `[vm]`: resources of every VM.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct VmConfig {
    /// Virtual CPUs (default 4).
    pub cpus: u32,
    /// Memory in GiB (default 6).
    pub memory_gib: u32,
    /// Maximum disk size in GiB (default 40); the disk only uses what the guest writes.
    pub disk_gib: u32,
}

impl Default for VmConfig {
    fn default() -> Self {
        Self {
            cpus: 4,
            memory_gib: 6,
            disk_gib: 40,
        }
    }
}

/// `[network]`: guest networking.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct NetworkConfig {
    /// Block guest traffic to the local network while allowing the Internet (default `true`).
    pub block_lan: bool,
    /// DNS resolvers used by the guest instead of the host resolver.
    pub dns: Vec<IpAddr>,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            block_lan: true,
            dns: vec![
                IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
                IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9)),
            ],
        }
    }
}

/// `[tools]`: tools installed in the base VM.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one independent on/off switch per tool"
)]
pub struct ToolsConfig {
    /// Node.js (via nvm), npm and pnpm.
    pub node: bool,
    /// Python 3 and uv.
    pub python: bool,
    /// Rootless Docker.
    pub docker: bool,
}

impl Default for ToolsConfig {
    fn default() -> Self {
        Self {
            node: true,
            python: true,
            docker: true,
        }
    }
}

/// `[personal]`: optional personal setup. Everything is off by default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one independent on/off switch per feature"
)]
pub struct PersonalConfig {
    /// Copy the host Neovim config, matching the host Neovim and plugin versions.
    pub neovim: bool,
    /// Copy the host Starship config.
    pub starship: bool,
    /// Login shell inside the VM.
    pub shell: Shell,
    /// LazyVim extras enabled only inside the VM, e.g. `lang.typescript`.
    pub nvim_extras: Vec<NvimExtra>,
    /// Copy from the VM to the host clipboard through OSC 52.
    pub clipboard: bool,
}

/// Login shell inside the VM.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shell {
    /// GNU Bash.
    #[default]
    Bash,
    /// Zsh with autosuggestions and syntax highlighting.
    Zsh,
}

/// A validated LazyVim extra name such as `lang.typescript`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct NvimExtra(String);

impl NvimExtra {
    /// The extra name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for NvimExtra {
    type Error = String;

    fn try_from(value: String) -> std::result::Result<Self, Self::Error> {
        let valid = !value.is_empty()
            && value.len() <= 100
            && value.starts_with(|c: char| c.is_ascii_lowercase())
            && value.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-')
            });
        if valid {
            Ok(Self(value))
        } else {
            Err(format!(
                "invalid LazyVim extra {value:?}: use lowercase letters, digits, '.', '_' or '-' \
                 (for example \"lang.typescript\")"
            ))
        }
    }
}

impl Config {
    /// Parses `source` (the contents of `origin`) without semantic validation.
    ///
    /// # Errors
    ///
    /// [`Error::Parse`] for TOML syntax errors, unknown keys, wrong types and invalid values; the
    /// error names `origin`, the line and column, and the offending line.
    pub fn parse(source: &str, origin: &Path) -> Result<Self> {
        toml::from_str(source).map_err(|err| Error::parse(origin, source, &err))
    }

    /// Checks limits that depend on the host.
    ///
    /// # Errors
    ///
    /// [`Error::Invalid`] naming the key, its value and the allowed range.
    pub fn validate(&self, host: &HostLimits, origin: &Path) -> Result<()> {
        let invalid = |key: &'static str, value: String, reason: String| {
            Err(Error::Invalid {
                origin: origin.to_path_buf(),
                key,
                value,
                reason,
            })
        };
        let vm = &self.vm;
        if vm.cpus < MIN_CPUS || vm.cpus > host.cpus {
            return invalid(
                "vm.cpus",
                vm.cpus.to_string(),
                format!(
                    "must be between {MIN_CPUS} and {} (CPUs on this machine)",
                    host.cpus
                ),
            );
        }
        if vm.memory_gib < MIN_MEMORY_GIB || vm.memory_gib > host.memory_gib {
            return invalid(
                "vm.memory_gib",
                vm.memory_gib.to_string(),
                format!(
                    "must be between {MIN_MEMORY_GIB} and {} (GiB of RAM on this machine)",
                    host.memory_gib
                ),
            );
        }
        if !(MIN_DISK_GIB..=MAX_DISK_GIB).contains(&vm.disk_gib) {
            return invalid(
                "vm.disk_gib",
                vm.disk_gib.to_string(),
                format!("must be between {MIN_DISK_GIB} and {MAX_DISK_GIB}"),
            );
        }
        if self.network.dns.is_empty() {
            return invalid(
                "network.dns",
                "[]".to_owned(),
                "needs at least one resolver (omit the key to use the defaults)".to_owned(),
            );
        }
        Ok(())
    }
}

/// Loads and validates the configuration at `path`; a missing file yields the defaults.
///
/// # Errors
///
/// [`Error::Read`] if the file exists but cannot be read, [`Error::Parse`] for invalid TOML or
/// unknown keys, and [`Error::Invalid`] when a value is outside the host limits.
pub fn load(path: &Path, host: &HostLimits) -> Result<Config> {
    let config = match fs::read_to_string(path) {
        Ok(source) => Config::parse(&source, path)?,
        Err(err) if err.kind() == io::ErrorKind::NotFound => Config::default(),
        Err(source) => {
            return Err(Error::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    config.validate(host, path)?;
    Ok(config)
}
