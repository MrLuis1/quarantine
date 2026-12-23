//! Typed view of `limactl list --json`.

use std::path::PathBuf;

use serde::Deserialize;

use super::error::{Error, Result};

/// Lifecycle state of an instance.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub enum InstanceStatus {
    /// The VM is running.
    Running,
    /// The VM exists and is stopped.
    Stopped,
    /// Lima could not inspect the instance (corrupt or half-created).
    Broken,
    /// A state this version of quarantine does not know (kept verbatim).
    Unknown(String),
}

impl From<String> for InstanceStatus {
    fn from(value: String) -> Self {
        match value.as_str() {
            "Running" => Self::Running,
            "Stopped" => Self::Stopped,
            "Broken" => Self::Broken,
            _ => Self::Unknown(value),
        }
    }
}

/// One instance as reported by `limactl list --json`. Unknown fields are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Instance {
    /// Instance name. Kept as a plain string: instances not created by quarantine may not
    /// satisfy [`super::InstanceName`]'s rules.
    pub name: String,
    /// Lifecycle state.
    pub status: InstanceStatus,
    /// Instance directory on the host (e.g. `~/.lima/<name>`).
    pub dir: PathBuf,
    /// Virtualization backend (`vz`, `qemu`, ...); empty if Lima did not report it.
    #[serde(default)]
    pub vm_type: String,
    /// Guest architecture (`aarch64`, `x86_64`, ...); empty if Lima did not report it.
    #[serde(default)]
    pub arch: String,
    /// Virtual CPUs (0 if not reported).
    #[serde(default)]
    pub cpus: u32,
    /// Memory in bytes (0 if not reported).
    #[serde(default)]
    pub memory: u64,
    /// Disk size in bytes (0 if not reported).
    #[serde(default)]
    pub disk: u64,
    /// The instance configuration as resolved by Lima (defaults applied), kept untyped so
    /// callers such as `policy` read exactly what Lima will use. `Null` if not reported.
    #[serde(default)]
    pub config: serde_json::Value,
}

/// Parses `limactl list --json` output.
///
/// Lima prints one JSON object per instance (one per line); a JSON array is also accepted.
/// Empty output means no instances.
///
/// # Errors
/// [`Error::InvalidJson`] when the output is not a sequence of instance objects.
pub fn parse_list_json(output: &str) -> Result<Vec<Instance>> {
    let invalid = |source| Error::InvalidJson {
        command: "limactl list --json".to_owned(),
        source,
    };
    if output.trim_start().starts_with('[') {
        return serde_json::from_str(output).map_err(invalid);
    }
    serde_json::Deserializer::from_str(output)
        .into_iter::<Instance>()
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(invalid)
}

#[cfg(test)]
mod tests {
    use super::{Error, InstanceStatus, parse_list_json};

    const STOPPED: &str = include_str!("../../tests/fixtures/limactl-list-stopped.ndjson");

    #[test]
    fn parses_real_sanitized_record() {
        let list = parse_list_json(STOPPED).unwrap();
        assert_eq!(list.len(), 1);
        let i = &list[0];
        assert_eq!(i.name, "sbx-base");
        assert_eq!(i.status, InstanceStatus::Stopped);
        assert_eq!(i.dir.to_str(), Some("/Users/tester/.lima/sbx-base"));
        assert_eq!(i.vm_type, "vz");
        assert_eq!(i.arch, "aarch64");
        assert_eq!(i.cpus, 4);
        assert_eq!(i.memory, 6_442_450_944);
        assert_eq!(i.disk, 42_949_672_960);
    }

    #[test]
    fn maps_every_status() {
        for (raw, expected) in [
            ("Running", InstanceStatus::Running),
            ("Stopped", InstanceStatus::Stopped),
            ("Broken", InstanceStatus::Broken),
            (
                "Hibernating",
                InstanceStatus::Unknown("Hibernating".to_owned()),
            ),
            ("", InstanceStatus::Unknown(String::new())),
        ] {
            let json = format!(r#"{{"name":"a","status":"{raw}","dir":"/d"}}"#);
            assert_eq!(parse_list_json(&json).unwrap()[0].status, expected);
        }
    }

    #[test]
    fn accepts_empty_output_multiple_lines_and_arrays() {
        assert_eq!(parse_list_json("").unwrap().len(), 0);
        assert_eq!(parse_list_json("\n").unwrap().len(), 0);
        let lines = "{\"name\":\"a\",\"status\":\"Running\",\"dir\":\"/a\"}\n\
                     {\"name\":\"b\",\"status\":\"Stopped\",\"dir\":\"/b\"}\n";
        let names: Vec<_> = parse_list_json(lines)
            .unwrap()
            .into_iter()
            .map(|i| i.name)
            .collect();
        assert_eq!(names, ["a", "b"]);
        let array = r#"[{"name":"a","status":"Running","dir":"/a"}]"#;
        assert_eq!(parse_list_json(array).unwrap().len(), 1);
    }

    #[test]
    fn malformed_input_is_a_typed_error() {
        for bad in [
            "not json",
            "{\"name\":\"a\"",
            "{\"name\":\"a\",\"dir\":\"/a\"}",
            "{\"name\":\"a\",\"status\":\"Running\",\"dir\":\"/a\",\"cpus\":\"four\"}",
            "[1,2]",
        ] {
            assert!(
                matches!(parse_list_json(bad), Err(Error::InvalidJson { .. })),
                "{bad:?} should be rejected"
            );
        }
    }
}
