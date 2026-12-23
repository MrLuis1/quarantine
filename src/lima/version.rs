//! Engine version parsing and the supported minimum.

use std::fmt;

use super::error::{Error, Result};

/// Oldest supported Lima release: 2.3.0 introduced `networkOpts.hostLoopback`, which
/// quarantine relies on to make the Mac's loopback unreachable from the guest.
pub const MINIMUM_VERSION: Version = Version {
    major: 2,
    minor: 3,
    patch: 0,
};

/// A `major.minor.patch` release number. Pre-release/build suffixes are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    /// Major component.
    pub major: u32,
    /// Minor component.
    pub minor: u32,
    /// Patch component.
    pub patch: u32,
}

impl Version {
    /// Parses the output of `limactl --version` (e.g. `limactl version 2.3.1`), or a bare
    /// version such as `2.3.1` / `v2.3.1-beta.1`.
    ///
    /// # Errors
    /// [`Error::InvalidVersion`] when no `major.minor.patch` triple is found.
    pub fn parse(output: &str) -> Result<Self> {
        let trimmed = output.trim();
        let invalid = || Error::InvalidVersion {
            output: trimmed.to_owned(),
        };
        let token = trimmed.split_whitespace().last().ok_or_else(invalid)?;
        let token = token.strip_prefix('v').unwrap_or(token);
        let core = token.split(['-', '+']).next().unwrap_or(token);
        let mut parts = core.split('.');
        let mut next = || -> Result<u32> {
            parts
                .next()
                .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|p| p.parse().ok())
                .ok_or_else(invalid)
        };
        let version = Self {
            major: next()?,
            minor: next()?,
            patch: next()?,
        };
        if parts.next().is_some() {
            return Err(invalid());
        }
        Ok(version)
    }

    /// Returns `self` if it is at least [`MINIMUM_VERSION`].
    ///
    /// # Errors
    /// [`Error::UnsupportedVersion`] for older releases.
    pub fn ensure_supported(self) -> Result<Self> {
        if self >= MINIMUM_VERSION {
            Ok(self)
        } else {
            Err(Error::UnsupportedVersion {
                found: self,
                minimum: MINIMUM_VERSION,
            })
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[cfg(test)]
mod tests {
    use super::{Error, Version};

    fn v(major: u32, minor: u32, patch: u32) -> Version {
        Version {
            major,
            minor,
            patch,
        }
    }

    #[test]
    fn parses_limactl_output_and_bare_versions() {
        assert_eq!(
            Version::parse("limactl version 2.3.1\n").unwrap(),
            v(2, 3, 1)
        );
        assert_eq!(Version::parse("2.3.0").unwrap(), v(2, 3, 0));
        assert_eq!(
            Version::parse("limactl version v2.4.0-beta.1").unwrap(),
            v(2, 4, 0)
        );
        assert_eq!(
            Version::parse("limactl version 2.3.1-5-gabc123").unwrap(),
            v(2, 3, 1)
        );
    }

    #[test]
    fn rejects_garbage() {
        for bad in [
            "",
            "   ",
            "limactl version",
            "garbage",
            "2.3",
            "2.3.x",
            "2.3.1.4",
            "-2.3.1",
        ] {
            assert!(
                matches!(Version::parse(bad), Err(Error::InvalidVersion { .. })),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn minimum_is_2_3_0() {
        assert!(matches!(
            v(2, 2, 9).ensure_supported(),
            Err(Error::UnsupportedVersion { found, minimum }) if found == v(2, 2, 9) && minimum == v(2, 3, 0)
        ));
        assert!(v(1, 9, 9).ensure_supported().is_err());
        assert_eq!(v(2, 3, 0).ensure_supported().unwrap(), v(2, 3, 0));
        assert_eq!(v(3, 0, 0).ensure_supported().unwrap(), v(3, 0, 0));
    }

    #[test]
    fn unsupported_message_explains_why() {
        let err = v(2, 2, 1).ensure_supported().unwrap_err();
        assert_eq!(
            err.to_string(),
            "Lima 2.2.1 is not supported: quarantine needs Lima 2.3.0 or newer \
             (required for `networkOpts.hostLoopback`)"
        );
    }
}
