//! `quarantine doctor`: read-only diagnosis of the engine, the configuration and every VM.
//!
//! It never starts, stops or changes anything. Running VMs get the full isolation check
//! (configuration and guest); stopped VMs get the configuration checks only.

use std::io::Write;
use std::path::Path;

use serde_json::Value;

use crate::config::Config;
use crate::lima::{InstanceName, InstanceStatus, VmEngine};
use crate::policy::{self, Outcome, Role};
use crate::template;

use super::{BASE_NAME, Error, Result, display_name};

/// Severity of one diagnosis line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Ok,
    Warn,
    Fail,
}

/// Collects lines and counts problems.
struct Report<'a> {
    out: &'a mut dyn Write,
    failures: usize,
    warnings: usize,
}

impl Report<'_> {
    fn line(&mut self, level: Level, text: &str) -> Result<()> {
        let mark = match level {
            Level::Ok => "✓",
            Level::Warn => {
                self.warnings += 1;
                "!"
            }
            Level::Fail => {
                self.failures += 1;
                "✗"
            }
        };
        writeln!(self.out, "{mark} {text}")?;
        Ok(())
    }
}

/// Runs every check, writing one line per finding to `out`. With `only` (a sandbox name or
/// `base`), just that VM is checked, plus the engine and the configuration.
///
/// `config` is the result of loading `config_path`; an invalid configuration is reported, not
/// returned early, so the rest of the diagnosis still runs.
///
/// # Errors
///
/// [`Error::Unhealthy`] when at least one check failed (warnings alone do not fail; a name in
/// `only` that matches no VM is a failure), and [`Error::Io`] if writing fails.
pub fn doctor(
    engine: &dyn VmEngine,
    out: &mut dyn Write,
    config_path: &Path,
    config: std::result::Result<Config, Error>,
    only: Option<&str>,
) -> Result<()> {
    let mut report = Report {
        out,
        failures: 0,
        warnings: 0,
    };

    match engine.supported_version() {
        Ok(version) => report.line(Level::Ok, &format!("Lima {version}"))?,
        Err(err) => report.line(Level::Fail, &err.to_string())?,
    }

    let config = match config {
        Ok(config) => {
            let source = if config_path.exists() {
                format!("Configuration {} is valid", config_path.display())
            } else {
                format!(
                    "No configuration file at {}; using the defaults",
                    config_path.display()
                )
            };
            report.line(Level::Ok, &source)?;
            Some(config)
        }
        Err(err) => {
            report.line(Level::Fail, &err.to_string())?;
            None
        }
    };

    match engine.list() {
        Ok(instances) => {
            let mut base_seen = false;
            let mut matched = false;
            for instance in instances {
                let Some(name) = display_name(&instance.name) else {
                    continue;
                };
                if only.is_some_and(|wanted| wanted != name) {
                    continue;
                }
                matched = true;
                let role = if name == BASE_NAME {
                    Role::Base
                } else {
                    Role::Sandbox
                };
                base_seen |= role == Role::Base;
                if role == Role::Base
                    && let Some(config) = &config
                {
                    let drift = drift(config, &instance.config);
                    if drift.is_empty() {
                        report.line(Level::Ok, "The base VM matches the current configuration")?;
                    } else {
                        report.line(
                                Level::Warn,
                                &format!(
                                    "The base VM was built with a different configuration ({}); \
                                     new sandboxes will not reflect it until `quarantine init --rebuild`",
                                    drift.join(", ")
                                ),
                            )?;
                    }
                }
                check_isolation(engine, &mut report, name, &instance, role)?;
            }
            if let Some(wanted) = only
                && !matched
            {
                // Reported like any other finding, so earlier failures and the summary still show.
                report.line(
                    Level::Fail,
                    &format!("There is no VM named {wanted:?}; see `quarantine list`"),
                )?;
            }
            if only.is_none() && !base_seen {
                report.line(
                    Level::Warn,
                    "There is no base VM yet; build it with `quarantine init`",
                )?;
            }
        }
        Err(err) => report.line(Level::Fail, &err.to_string())?,
    }

    let summary = match (report.failures, report.warnings) {
        (0, 0) => "Everything looks good.".to_owned(),
        (0, w) => format!("No problems found; {w} warning(s)."),
        (f, w) => format!("{f} problem(s) and {w} warning(s) found."),
    };
    writeln!(report.out, "{summary}")?;
    if report.failures == 0 {
        Ok(())
    } else {
        Err(Error::Unhealthy(report.failures))
    }
}

fn check_isolation(
    engine: &dyn VmEngine,
    report: &mut Report<'_>,
    name: &str,
    instance: &crate::lima::Instance,
    role: Role,
) -> Result<()> {
    let label = if role == Role::Base {
        "base VM".to_owned()
    } else {
        format!("sandbox {name}")
    };
    let failures: Vec<String> = if instance.status == InstanceStatus::Running {
        let Ok(instance_name) = InstanceName::new(instance.name.clone()) else {
            return report.line(Level::Fail, &format!("{label}: unexpected instance name"));
        };
        match policy::inspect(engine, &instance_name, role) {
            Ok(inspected) => inspected
                .failures()
                .map(|(c, why)| format!("{}: {why}", c.description()))
                .collect(),
            Err(err) => {
                // The state is unknown, not proven weak: say so (it still counts as a failure).
                return report.line(
                    Level::Fail,
                    &format!("{label}: could not verify its isolation: {err}"),
                );
            }
        }
    } else {
        policy::check_config(&instance.config)
            .into_iter()
            .filter_map(|f| match f.outcome {
                Outcome::Fail(why) => Some(format!("{}: {why}", f.check.description())),
                Outcome::Pass => None,
            })
            .collect()
    };
    let scope = if instance.status == InstanceStatus::Running {
        "fully checked"
    } else {
        "stopped; configuration checked"
    };
    if failures.is_empty() {
        report.line(Level::Ok, &format!("{label} is isolated ({scope})"))
    } else {
        report.line(
            Level::Fail,
            &format!("{label} is NOT isolated ({scope}): {}", failures.join("; ")),
        )
    }
}

/// Settings where the base VM differs from what the current configuration would build.
fn drift(config: &Config, built: &Value) -> Vec<String> {
    let Ok(expected) = serde_json::from_str::<Value>(&template::render(config)) else {
        return vec!["the expected template could not be read".to_owned()];
    };
    let mut changed = Vec::new();
    for (pointer, label) in [
        ("/cpus", "vm.cpus"),
        ("/memory", "vm.memory_gib"),
        ("/disk", "vm.disk_gib"),
        ("/dns", "network.dns"),
    ] {
        if expected.pointer(pointer) != built.pointer(pointer)
            && !changed.iter().any(|c| c == label)
        {
            changed.push(label.to_owned());
        }
    }
    if let Some(params) = expected.get("param").and_then(Value::as_object) {
        for (key, value) in params {
            let label = param_label(key);
            if built.pointer(&format!("/param/{key}")) != Some(value) && !changed.contains(&label) {
                changed.push(label);
            }
        }
    }
    changed
}

fn param_label(key: &str) -> String {
    match key {
        "QUARANTINE_BLOCK_LAN" => "network.block_lan".to_owned(),
        "QUARANTINE_DNS_V4" | "QUARANTINE_DNS_V6" => "network.dns".to_owned(),
        "QUARANTINE_NODE" => "tools.node".to_owned(),
        "QUARANTINE_PYTHON" => "tools.python".to_owned(),
        "QUARANTINE_DOCKER" => "tools.docker".to_owned(),
        "QUARANTINE_PERSONAL" => "personal".to_owned(),
        other => other.to_owned(),
    }
}
