//! Validated VM instance names.

use std::fmt;
use std::str::FromStr;

/// A Lima-safe instance name, validated at construction.
///
/// Rules: 1 to [`InstanceName::MAX_LEN`] characters; only lowercase ASCII letters, digits and
/// `-`; must start and end with a letter or digit. Lima derives the guest hostname
/// (`lima-<name>`) and on-disk socket paths from the name, so anything else is rejected.
/// No quarantine-specific prefix is applied here.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstanceName(String);

/// The rule an invalid instance name broke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NameRule {
    /// The name is empty.
    Empty,
    /// The name is longer than [`InstanceName::MAX_LEN`].
    TooLong,
    /// The name contains a character other than `a-z`, `0-9` or `-`.
    InvalidChar(char),
    /// The name starts with `-`.
    LeadingHyphen,
    /// The name ends with `-`.
    TrailingHyphen,
}

impl fmt::Display for NameRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("it is empty"),
            Self::TooLong => write!(f, "it is longer than {} characters", InstanceName::MAX_LEN),
            Self::InvalidChar(c) => write!(
                f,
                "{c:?} is not allowed (use lowercase letters, digits and '-')"
            ),
            Self::LeadingHyphen => f.write_str("it must start with a letter or digit"),
            Self::TrailingHyphen => f.write_str("it must end with a letter or digit"),
        }
    }
}

/// Error returned when a string is not a valid [`InstanceName`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid instance name {name:?}: {rule}")]
pub struct InvalidInstanceName {
    /// The rejected input.
    pub name: String,
    /// The rule it broke.
    pub rule: NameRule,
}

impl InstanceName {
    /// Maximum length. Keeps `lima-<name>` a valid DNS label and leaves room for Lima's unix
    /// socket paths under `~/.lima/<name>/` (macOS limits those to 104 bytes).
    pub const MAX_LEN: usize = 40;

    /// Validates `name`.
    ///
    /// # Errors
    /// [`InvalidInstanceName`] naming the first rule the input breaks.
    pub fn new(name: impl Into<String>) -> Result<Self, InvalidInstanceName> {
        let name = name.into();
        match check(&name) {
            Ok(()) => Ok(Self(name)),
            Err(rule) => Err(InvalidInstanceName { name, rule }),
        }
    }

    /// The name as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn check(name: &str) -> Result<(), NameRule> {
    if name.is_empty() {
        return Err(NameRule::Empty);
    }
    if let Some(c) = name
        .chars()
        .find(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-'))
    {
        return Err(NameRule::InvalidChar(c));
    }
    if name.len() > InstanceName::MAX_LEN {
        return Err(NameRule::TooLong);
    }
    if name.starts_with('-') {
        return Err(NameRule::LeadingHyphen);
    }
    if name.ends_with('-') {
        return Err(NameRule::TrailingHyphen);
    }
    Ok(())
}

impl fmt::Display for InstanceName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for InstanceName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl FromStr for InstanceName {
    type Err = InvalidInstanceName;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl TryFrom<String> for InstanceName {
    type Error = InvalidInstanceName;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl TryFrom<&str> for InstanceName {
    type Error = InvalidInstanceName;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

#[cfg(test)]
mod tests {
    use super::{InstanceName, NameRule};

    fn rule(name: &str) -> NameRule {
        InstanceName::new(name).unwrap_err().rule
    }

    #[test]
    fn accepts_lima_safe_names() {
        for name in [
            "a",
            "0",
            "sbx-base",
            "q-demo-123",
            &"a".repeat(InstanceName::MAX_LEN),
        ] {
            assert_eq!(InstanceName::new(name).unwrap().as_str(), name);
        }
    }

    #[test]
    fn rejects_each_rule() {
        assert_eq!(rule(""), NameRule::Empty);
        assert_eq!(rule("Demo"), NameRule::InvalidChar('D'));
        assert_eq!(rule("-demo"), NameRule::LeadingHyphen);
        assert_eq!(rule("demo-"), NameRule::TrailingHyphen);
        assert_eq!(
            rule(&"a".repeat(InstanceName::MAX_LEN + 1)),
            NameRule::TooLong
        );
        assert_eq!(rule("my vm"), NameRule::InvalidChar(' '));
        assert_eq!(rule("a/b"), NameRule::InvalidChar('/'));
        assert_eq!(rule("../x"), NameRule::InvalidChar('.'));
        assert_eq!(rule("ñ"), NameRule::InvalidChar('ñ'));
    }

    #[test]
    fn error_message_names_input_and_rule() {
        let err = InstanceName::new("a/b").unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid instance name \"a/b\": '/' is not allowed (use lowercase letters, digits and '-')"
        );
    }
}
