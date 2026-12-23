//! Limits of the host machine used to validate `[vm]`.

use std::process::{Command, Stdio};
use std::thread;

use super::{Error, Result};

const GIB: u64 = 1024 * 1024 * 1024;
/// Absolute path so a manipulated `PATH` cannot substitute the binary. macOS only (v0.1 scope).
const SYSCTL: &str = "/usr/sbin/sysctl";

/// CPUs and memory available on the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostLimits {
    /// Logical CPUs.
    pub cpus: u32,
    /// Physical memory in GiB, rounded down.
    pub memory_gib: u32,
}

impl HostLimits {
    /// Reads the limits of this machine (`available_parallelism` and `/usr/sbin/sysctl -n hw.memsize`).
    ///
    /// macOS only: other platforms need their own memory probe when they are supported.
    ///
    /// # Errors
    ///
    /// [`Error::HostLimits`] if either value cannot be read.
    pub fn detect() -> Result<Self> {
        let cpus = thread::available_parallelism()
            .map_err(|err| Error::HostLimits {
                reason: format!("CPU count: {err}"),
            })?
            .get();
        let output = Command::new(SYSCTL)
            .args(["-n", "hw.memsize"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(|err| Error::HostLimits {
                reason: format!("`sysctl -n hw.memsize`: {err}"),
            })?;
        if !output.status.success() {
            return Err(Error::HostLimits {
                reason: "`sysctl -n hw.memsize` failed".to_owned(),
            });
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let bytes: u64 = text.trim().parse().map_err(|_| Error::HostLimits {
            reason: format!("unexpected `sysctl -n hw.memsize` output {:?}", text.trim()),
        })?;
        Ok(Self {
            cpus: u32::try_from(cpus).unwrap_or(u32::MAX),
            memory_gib: u32::try_from(bytes / GIB).unwrap_or(u32::MAX),
        })
    }
}
