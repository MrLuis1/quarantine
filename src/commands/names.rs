//! Mapping between the short names users type and Lima instance names.

use crate::lima::InstanceName;

use super::{Error, Result};

/// Prefix of every Lima instance quarantine manages.
pub const INSTANCE_PREFIX: &str = "quarantine-";

/// User-facing name of the base VM, reserved for it.
pub const BASE_NAME: &str = "base";

/// Lima instance name of the base VM.
pub const BASE_INSTANCE: &str = "quarantine-base";

/// Longest sandbox name, so the prefixed instance name stays within Lima's limit.
pub const MAX_NAME_LEN: usize = InstanceName::MAX_LEN - INSTANCE_PREFIX.len();

/// The base VM's instance name.
///
/// # Errors
///
/// Never in practice: [`BASE_INSTANCE`] is a valid name (checked by a unit test).
pub fn base_instance() -> Result<InstanceName> {
    InstanceName::new(BASE_INSTANCE).map_err(|e| Error::InvalidName {
        name: BASE_INSTANCE.to_owned(),
        reason: e.to_string(),
    })
}

/// The instance name for a user-facing sandbox name such as `my-repo`.
///
/// # Errors
///
/// [`Error::InvalidName`] when the name is empty, too long, reserved (`base`) or uses characters
/// other than lowercase letters, digits and `-` (it must start and end with a letter or digit).
pub fn sandbox_instance(name: &str) -> Result<InstanceName> {
    let invalid = |reason: &str| Error::InvalidName {
        name: name.to_owned(),
        reason: reason.to_owned(),
    };
    if name == BASE_NAME {
        return Err(invalid("`base` is reserved for the base VM"));
    }
    if name.is_empty() || name.len() > MAX_NAME_LEN {
        return Err(invalid(&format!("use 1 to {MAX_NAME_LEN} characters")));
    }
    let allowed = name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !allowed || name.starts_with('-') || name.ends_with('-') {
        return Err(invalid(
            "use lowercase letters, digits and '-', starting and ending with a letter or digit",
        ));
    }
    InstanceName::new(format!("{INSTANCE_PREFIX}{name}")).map_err(|e| invalid(&e.to_string()))
}

/// The user-facing name of a quarantine instance (`quarantine-x` → `x`), or `None` for
/// instances quarantine does not manage.
#[must_use]
pub fn display_name(instance: &str) -> Option<&str> {
    instance
        .strip_prefix(INSTANCE_PREFIX)
        .filter(|n| !n.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_instance_name_is_valid() {
        assert!(InstanceName::new(BASE_INSTANCE).is_ok());
        assert_eq!(display_name(BASE_INSTANCE), Some(BASE_NAME));
        assert_eq!(base_instance().unwrap().as_str(), BASE_INSTANCE);
    }
}
