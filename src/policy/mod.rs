//! The isolation guard: verifies a VM is still isolated before quarantine uses it.
//!
//! Two layers of checks:
//!
//! - **Configuration**, read from the configuration Lima resolved for the instance (what Lima
//!   will actually apply), not from what quarantine intended to write.
//! - **Inside the guest**, while it runs: the egress firewall is loaded, no host filesystem is
//!   mounted, no SSH agent is reachable and, for sandboxes, `sudo` needs a password.
//!
//! Every check fails closed: a missing or unexpected value is a failure, never a pass.

use std::fmt;

use serde_json::Value;

use crate::lima::{self, InstanceName, InstanceStatus, VmEngine};
use crate::template::{FIREWALL_TABLE, GUEST_USER};

/// What the VM is used for; sandboxes get stricter checks than the base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The clean base VM. It never runs third-party code and keeps passwordless `sudo` for
    /// maintenance.
    Base,
    /// A disposable VM that runs third-party code.
    Sandbox,
}

/// One isolation property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Check {
    /// No host folder is shared with the VM.
    NoMounts,
    /// The SSH agent is not forwarded.
    NoAgentForwarding,
    /// The host's SSH public keys are not copied into the VM.
    NoHostKeys,
    /// X11 is not forwarded.
    NoX11Forwarding,
    /// Guest ports are reachable only from the host loopback; no sockets are forwarded.
    PortsOnLoopbackOnly,
    /// The guest cannot reach the host's own loopback services.
    HostLoopbackBlocked,
    /// No extra networks bridge the VM to the local network.
    NoExtraNetworks,
    /// The host proxy settings are not copied into the VM.
    NoProxyPropagation,
    /// The host resolver is not used.
    NoHostResolver,
    /// containerd is not set up by Lima.
    NoContainerd,
    /// No files are copied from the guest to the host.
    NoCopyToHost,
    /// The guest user is the anonymous quarantine user.
    AnonymousUser,
    /// The VM uses Apple's Virtualization.framework.
    VirtualizationFramework,
    /// The egress firewall is loaded in the guest.
    FirewallLoaded,
    /// No host filesystem is mounted in the guest.
    NoGuestMounts,
    /// No SSH agent socket is reachable in the guest.
    NoGuestAgent,
    /// `sudo` asks for this sandbox's password.
    SudoNeedsPassword,
}

impl Check {
    /// One-line description of the property, for reports.
    #[must_use]
    pub fn description(self) -> &'static str {
        match self {
            Self::NoMounts => "no folders shared with the host",
            Self::NoAgentForwarding => "SSH agent not forwarded",
            Self::NoHostKeys => "host SSH public keys not copied",
            Self::NoX11Forwarding => "X11 not forwarded",
            Self::PortsOnLoopbackOnly => "guest ports reachable only from 127.0.0.1, no sockets",
            Self::HostLoopbackBlocked => "host loopback services unreachable from the guest",
            Self::NoExtraNetworks => "no extra networks bridged to the local network",
            Self::NoProxyPropagation => "host proxy settings not copied",
            Self::NoHostResolver => "host DNS resolver not used",
            Self::NoContainerd => "Lima containerd disabled",
            Self::NoCopyToHost => "no files copied from the guest to the host",
            Self::AnonymousUser => "anonymous guest user",
            Self::VirtualizationFramework => "Apple Virtualization.framework (vz)",
            Self::FirewallLoaded => "egress firewall loaded",
            Self::NoGuestMounts => "no host filesystem mounted in the guest",
            Self::NoGuestAgent => "no SSH agent reachable in the guest",
            Self::SudoNeedsPassword => "sudo asks for the sandbox password",
        }
    }
}

/// Result of one check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The property holds.
    Pass,
    /// The property does not hold; the text says what was found.
    Fail(String),
}

/// A check and its outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// Which property.
    pub check: Check,
    /// Whether it holds.
    pub outcome: Outcome,
}

/// All findings for one instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Instance name.
    pub instance: String,
    /// One finding per check, in a stable order.
    pub findings: Vec<Finding>,
}

impl Report {
    /// `true` when every check passed.
    #[must_use]
    pub fn is_isolated(&self) -> bool {
        self.findings.iter().all(|f| f.outcome == Outcome::Pass)
    }

    /// The failed checks with what was found.
    pub fn failures(&self) -> impl Iterator<Item = (Check, &str)> {
        self.findings.iter().filter_map(|f| match &f.outcome {
            Outcome::Fail(why) => Some((f.check, why.as_str())),
            Outcome::Pass => None,
        })
    }
}

/// Why a VM cannot be used.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The engine could not be queried.
    #[error(transparent)]
    Engine(#[from] lima::Error),
    /// The in-guest checks need a running VM.
    #[error("{name} is not running (status: {status}); start it before checking its isolation")]
    NotRunning {
        /// Instance name.
        name: String,
        /// Reported status.
        status: String,
    },
    /// At least one isolation check failed.
    #[error("{}", not_isolated_message(.0))]
    NotIsolated(Report),
}

fn not_isolated_message(report: &Report) -> String {
    use fmt::Write as _;
    let mut reasons = String::new();
    for (check, why) in report.failures() {
        // Writing to a `String` cannot fail.
        let _ = write!(reasons, "\n  - {}: {why}", check.description());
    }
    format!(
        "{} is not isolated; refusing to use it:{reasons}",
        report.instance
    )
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pass => f.write_str("ok"),
            Self::Fail(why) => write!(f, "FAILED: {why}"),
        }
    }
}

/// Checks the configuration Lima resolved for an instance (`limactl list --json`'s `config`).
#[must_use]
pub fn check_config(config: &Value) -> Vec<Finding> {
    let at = |pointer: &str| config.pointer(pointer).unwrap_or(&Value::Null);
    let is_false = |pointer: &str| -> Outcome {
        match at(pointer) {
            Value::Bool(false) => Outcome::Pass,
            other => Outcome::Fail(format!("`{}` is {other}", dotted(pointer))),
        }
    };
    let empty = |pointer: &str| -> Outcome {
        match at(pointer) {
            Value::Null => Outcome::Pass,
            Value::Array(items) if items.is_empty() => Outcome::Pass,
            other => Outcome::Fail(format!("`{}` is {other}", dotted(pointer))),
        }
    };
    let all = |outcomes: [Outcome; 2]| {
        outcomes
            .into_iter()
            .find(|o| *o != Outcome::Pass)
            .unwrap_or(Outcome::Pass)
    };
    let equals = |pointer: &str, expected: &str| -> Outcome {
        match at(pointer) {
            Value::String(s) if s == expected => Outcome::Pass,
            other => Outcome::Fail(format!(
                "`{}` is {other}, expected {expected:?}",
                dotted(pointer)
            )),
        }
    };

    vec![
        finding(Check::NoMounts, empty("/mounts")),
        finding(Check::NoAgentForwarding, is_false("/ssh/forwardAgent")),
        finding(Check::NoHostKeys, is_false("/ssh/loadDotSSHPubKeys")),
        finding(
            Check::NoX11Forwarding,
            all([
                is_false("/ssh/forwardX11"),
                is_false("/ssh/forwardX11Trusted"),
            ]),
        ),
        finding(
            Check::PortsOnLoopbackOnly,
            port_forwards(at("/portForwards")),
        ),
        finding(
            Check::HostLoopbackBlocked,
            is_false("/networkOpts/hostLoopback"),
        ),
        finding(Check::NoExtraNetworks, empty("/networks")),
        finding(Check::NoProxyPropagation, is_false("/propagateProxyEnv")),
        finding(Check::NoHostResolver, is_false("/hostResolver/enabled")),
        finding(
            Check::NoContainerd,
            all([is_false("/containerd/system"), is_false("/containerd/user")]),
        ),
        finding(Check::NoCopyToHost, empty("/copyToHost")),
        finding(Check::AnonymousUser, equals("/user/name", GUEST_USER)),
        finding(Check::VirtualizationFramework, equals("/vmType", "vz")),
    ]
}

/// Every port-forward rule must bind on the host loopback and forward no sockets.
fn port_forwards(rules: &Value) -> Outcome {
    let rules = match rules {
        Value::Null => return Outcome::Pass,
        Value::Array(rules) => rules,
        other => return Outcome::Fail(format!("`portForwards` is {other}")),
    };
    for rule in rules {
        if rule.get("ignore") == Some(&Value::Bool(true)) {
            continue;
        }
        for socket in ["guestSocket", "hostSocket"] {
            if rule.get(socket).is_some_and(|v| !v.is_null() && v != "") {
                return Outcome::Fail(format!("a rule forwards a socket: {rule}"));
            }
        }
        if rule.get("reverse") == Some(&Value::Bool(true)) {
            return Outcome::Fail(format!(
                "a rule forwards from the host into the guest: {rule}"
            ));
        }
        match rule.get("hostIP").and_then(Value::as_str) {
            Some("127.0.0.1" | "::1") => {}
            _ => return Outcome::Fail(format!("a rule is not bound to the host loopback: {rule}")),
        }
    }
    Outcome::Pass
}

/// Runs every check against `name`, which must be running.
///
/// # Errors
///
/// [`Error::Engine`] if Lima cannot be queried, [`Error::NotRunning`] if the VM is not running.
/// Failed checks are reported in the [`Report`], not as an error.
pub fn inspect(engine: &dyn VmEngine, name: &InstanceName, role: Role) -> Result<Report, Error> {
    let instance = engine.instance(name)?;
    if instance.status != InstanceStatus::Running {
        return Err(Error::NotRunning {
            name: instance.name,
            status: format!("{:?}", instance.status),
        });
    }
    let mut findings = check_config(&instance.config);
    findings.extend(check_guest(engine, name, role, &instance.config)?);
    Ok(Report {
        instance: instance.name,
        findings,
    })
}

/// Like [`inspect`], but refuses a VM that is not fully isolated.
///
/// # Errors
///
/// [`Error::NotIsolated`] with the full report when any check fails, plus the errors of
/// [`inspect`].
pub fn ensure_isolated(
    engine: &dyn VmEngine,
    name: &InstanceName,
    role: Role,
) -> Result<Report, Error> {
    let report = inspect(engine, name, role)?;
    if report.is_isolated() {
        Ok(report)
    } else {
        Err(Error::NotIsolated(report))
    }
}

/// Checks that only make sense inside a running guest. Commands are fixed strings: nothing
/// untrusted reaches the guest shell.
fn check_guest(
    engine: &dyn VmEngine,
    name: &InstanceName,
    role: Role,
    config: &Value,
) -> Result<Vec<Finding>, Error> {
    let mut findings = Vec::new();

    let firewall = engine.exec(
        name,
        &[
            "sudo",
            "-n",
            "/usr/sbin/nft",
            "list",
            "table",
            "inet",
            FIREWALL_TABLE,
        ],
        None,
    )?;
    let outcome = if firewall.success() {
        firewall_rules(&String::from_utf8_lossy(&firewall.stdout), config)
    } else {
        Outcome::Fail(format!("table inet {FIREWALL_TABLE} is not loaded"))
    };
    findings.push(finding(Check::FirewallLoaded, outcome));

    let mounts = engine.exec(
        name,
        &[
            "findmnt",
            "-rn",
            "-o",
            "TARGET",
            "-t",
            "virtiofs,9p,fuse.sshfs",
        ],
        None,
    )?;
    // findmnt exits 1 with no output when nothing matches; anything else is not a clean answer.
    let mounted = text(&mounts.stdout);
    let outcome = match mounts.code {
        Some(0 | 1) if mounted.is_empty() && text(&mounts.stderr).is_empty() => Outcome::Pass,
        Some(0) => Outcome::Fail(format!("mounted: {mounted}")),
        _ => probe_failed("findmnt", &mounts),
    };
    findings.push(finding(Check::NoGuestMounts, outcome));

    // printenv exits 1 with no output when the variable is unset.
    let agent = engine.exec(name, &["printenv", "SSH_AUTH_SOCK"], None)?;
    let outcome = match agent.code {
        Some(1) if text(&agent.stdout).is_empty() => Outcome::Pass,
        Some(0) => Outcome::Fail(format!("SSH_AUTH_SOCK={}", text(&agent.stdout))),
        _ => probe_failed("printenv", &agent),
    };
    findings.push(finding(Check::NoGuestAgent, outcome));

    if role == Role::Sandbox {
        // Only sudo's own refusal counts; a missing or broken sudo is not proof of a password.
        let sudo = engine.exec(name, &["sudo", "-n", "true"], None)?;
        let outcome = if sudo.success() {
            Outcome::Fail("sudo runs without a password".to_owned())
        } else if SUDO_NEEDS_AUTH
            .iter()
            .any(|m| text(&sudo.stderr).contains(m))
        {
            Outcome::Pass
        } else {
            probe_failed("sudo -n true", &sudo)
        };
        findings.push(finding(Check::SudoNeedsPassword, outcome));
    }
    Ok(findings)
}

/// The loaded ruleset must restrict DNS to the resolvers this VM was created with and, when
/// `block_lan` is on, block the local network. Expectations come from the Lima params of the
/// instance; if they are missing the check fails.
fn firewall_rules(rules: &str, config: &Value) -> Outcome {
    let param = |key: &str| {
        config
            .pointer(&format!("/param/{key}"))
            .and_then(Value::as_str)
    };
    let (Some(block_lan), Some(v4), Some(v6)) = (
        param("QUARANTINE_BLOCK_LAN"),
        param("QUARANTINE_DNS_V4"),
        param("QUARANTINE_DNS_V6"),
    ) else {
        return Outcome::Fail("the VM does not record its expected firewall settings".to_owned());
    };
    if !rules.contains("udp dport 53 reject") || !rules.contains("tcp dport 53 reject") {
        return Outcome::Fail("the DNS restriction rules are missing".to_owned());
    }
    if let Some(missing) = v4
        .split_whitespace()
        .chain(v6.split_whitespace())
        .find(|ip| !rules.contains(ip))
    {
        return Outcome::Fail(format!(
            "the configured DNS resolver {missing} is not allowed"
        ));
    }
    if block_lan == "true" && !rules.contains("192.168.0.0/16") {
        return Outcome::Fail("the local-network block is missing".to_owned());
    }
    Outcome::Pass
}

/// What `sudo -n` prints when it refuses for lack of a password: classic sudo, and sudo-rs
/// (the default in recent Ubuntu releases).
const SUDO_NEEDS_AUTH: [&str; 2] = [
    "a password is required",
    "interactive authentication is required",
];

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_owned()
}

fn probe_failed(command: &str, output: &lima::ExecOutput) -> Outcome {
    let code = output
        .code
        .map_or_else(|| "a signal".to_owned(), |c| format!("exit {c}"));
    Outcome::Fail(format!(
        "could not check (`{command}` ended with {code}: {})",
        text(&output.stderr)
    ))
}

fn finding(check: Check, outcome: Outcome) -> Finding {
    Finding { check, outcome }
}

/// `/ssh/forwardAgent` → `ssh.forwardAgent`.
fn dotted(pointer: &str) -> String {
    pointer.trim_start_matches('/').replace('/', ".")
}
