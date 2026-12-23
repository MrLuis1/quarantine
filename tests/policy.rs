//! The isolation guard through the public API, with a scripted engine (no real VMs).
#![cfg(feature = "testing")]

use quarantine::config::Config;
use quarantine::lima::fake::{FakeEngine, Response};
use quarantine::lima::{ExecOutput, Instance, InstanceName, parse_list_json};
use quarantine::policy::{self, Check, Error, Outcome, Role};
use quarantine::template;
use serde_json::{Value, json};

/// The configuration of a VM created from our own template.
fn our_config() -> Value {
    serde_json::from_str(&template::render(&Config::default())).unwrap()
}

fn instance(status: &str, config: &Value) -> Instance {
    let line =
        json!({ "name": "q-test", "status": status, "dir": "/tmp/q-test", "config": config });
    parse_list_json(&line.to_string()).unwrap().remove(0)
}

fn name() -> InstanceName {
    InstanceName::new("q-test").unwrap()
}

fn exec(code: i32, stdout: &str) -> Response {
    exec_err(code, stdout, "")
}

fn exec_err(code: i32, stdout: &str, stderr: &str) -> Response {
    Response::Exec(ExecOutput {
        code: Some(code),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    })
}

/// What `nft list table` prints in a VM created with the default config.
const FIREWALL_OK: &str = "table inet quarantine_fw {
	chain output {
		ip daddr { 1.1.1.1, 9.9.9.9 } udp dport 53 accept
		ip daddr { 1.1.1.1, 9.9.9.9 } tcp dport 53 accept
		udp dport 53 reject
		tcp dport 53 reject
		ip daddr { 10.0.0.0/8, 192.168.0.0/16 } reject
	}
}
";

/// `sudo -n true` refusing because a password is needed.
fn sudo_refuses() -> Response {
    exec_err(1, "", "sudo: a password is required")
}

/// A healthy guest: firewall loaded, nothing mounted, no agent, sudo needs a password.
fn healthy_guest(engine: FakeEngine, role: Role) -> FakeEngine {
    let engine = engine
        .respond(exec(0, FIREWALL_OK))
        .respond(exec(1, ""))
        .respond(exec(1, ""));
    if role == Role::Sandbox {
        engine.respond(sudo_refuses())
    } else {
        engine
    }
}

/// Sets `pointer` in `config`, creating a missing top-level key first.
fn set(config: &mut Value, pointer: &str, value: Value) {
    if config.pointer(pointer).is_none() {
        let key = pointer.trim_start_matches('/').to_owned();
        config.as_object_mut().unwrap().insert(key, Value::Null);
    }
    *config.pointer_mut(pointer).unwrap() = value;
}

fn outcome(findings: &[policy::Finding], check: Check) -> &Outcome {
    &findings.iter().find(|f| f.check == check).unwrap().outcome
}

#[test]
fn our_template_passes_every_config_check() {
    let findings = policy::check_config(&our_config());
    let failures: Vec<_> = findings
        .iter()
        .filter(|f| f.outcome != Outcome::Pass)
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
    assert_eq!(findings.len(), 13);
}

#[test]
fn each_weakened_setting_is_caught() {
    let cases: [(&str, Value, Check); 14] = [
        ("/mounts", json!([{ "location": "~" }]), Check::NoMounts),
        ("/ssh/forwardAgent", json!(true), Check::NoAgentForwarding),
        ("/ssh/loadDotSSHPubKeys", json!(true), Check::NoHostKeys),
        ("/ssh/forwardX11", json!(true), Check::NoX11Forwarding),
        (
            "/ssh/forwardX11Trusted",
            json!(true),
            Check::NoX11Forwarding,
        ),
        (
            "/portForwards",
            json!([{ "hostIP": "0.0.0.0" }]),
            Check::PortsOnLoopbackOnly,
        ),
        (
            "/portForwards",
            json!([{ "hostIP": "127.0.0.1", "hostSocket": "/tmp/docker.sock" }]),
            Check::PortsOnLoopbackOnly,
        ),
        (
            "/networkOpts/hostLoopback",
            json!(true),
            Check::HostLoopbackBlocked,
        ),
        (
            "/networks",
            json!([{ "lima": "shared" }]),
            Check::NoExtraNetworks,
        ),
        ("/propagateProxyEnv", json!(true), Check::NoProxyPropagation),
        ("/hostResolver/enabled", json!(true), Check::NoHostResolver),
        ("/containerd/user", json!(true), Check::NoContainerd),
        (
            "/copyToHost",
            json!([{ "guest": "/etc/passwd", "host": "/tmp/x" }]),
            Check::NoCopyToHost,
        ),
        ("/user/name", json!("luis"), Check::AnonymousUser),
    ];
    for (pointer, value, check) in cases {
        let mut config = our_config();
        set(&mut config, pointer, value);
        let findings = policy::check_config(&config);
        assert!(
            matches!(outcome(&findings, check), Outcome::Fail(_)),
            "{pointer}: {:?}",
            outcome(&findings, check)
        );
        let others = findings
            .iter()
            .filter(|f| f.check != check && f.outcome != Outcome::Pass)
            .count();
        assert_eq!(others, 0, "{pointer} should only fail {check:?}");
    }
}

#[test]
fn missing_settings_fail_closed() {
    let findings = policy::check_config(&json!({}));
    for check in [
        Check::NoAgentForwarding,
        Check::HostLoopbackBlocked,
        Check::AnonymousUser,
    ] {
        assert!(
            matches!(outcome(&findings, check), Outcome::Fail(_)),
            "{check:?}"
        );
    }
}

#[test]
fn a_healthy_sandbox_is_isolated_and_checked_with_fixed_commands() {
    let engine = healthy_guest(
        FakeEngine::new().respond(Response::List(vec![instance("Running", &our_config())])),
        Role::Sandbox,
    );
    let report = policy::ensure_isolated(&engine, &name(), Role::Sandbox).unwrap();
    assert!(report.is_isolated());
    assert_eq!(report.findings.len(), 17);
    let calls = format!("{:?}", engine.calls());
    for argv in [
        r#"["sudo", "-n", "/usr/sbin/nft", "list", "table", "inet", "quarantine_fw"]"#,
        r#"["findmnt", "-rn", "-o", "TARGET", "-t", "virtiofs,9p,fuse.sshfs"]"#,
        r#"["printenv", "SSH_AUTH_SOCK"]"#,
        r#"["sudo", "-n", "true"]"#,
    ] {
        assert!(calls.contains(argv), "{argv} not in {calls}");
    }
    assert_eq!(engine.remaining(), 0);
}

#[test]
fn the_base_does_not_require_a_sudo_password() {
    let engine = healthy_guest(
        FakeEngine::new().respond(Response::List(vec![instance("Running", &our_config())])),
        Role::Base,
    );
    let report = policy::ensure_isolated(&engine, &name(), Role::Base).unwrap();
    assert_eq!(report.findings.len(), 16);
    assert!(
        report
            .findings
            .iter()
            .all(|f| f.check != Check::SudoNeedsPassword)
    );
}

#[test]
fn guest_failures_refuse_the_vm_and_explain_why() {
    let engine = FakeEngine::new()
        .respond(Response::List(vec![instance("Running", &our_config())]))
        .respond(exec(1, "")) // firewall table missing
        .respond(exec(0, "/Users\n")) // a host folder is mounted
        .respond(exec(0, "/tmp/ssh-agent.sock\n")) // an agent socket
        .respond(exec(0, "")); // sudo without password
    let err = policy::ensure_isolated(&engine, &name(), Role::Sandbox).unwrap_err();
    let Error::NotIsolated(report) = &err else {
        panic!("{err:?}")
    };
    let failed: Vec<Check> = report.failures().map(|(c, _)| c).collect();
    assert_eq!(
        failed,
        [
            Check::FirewallLoaded,
            Check::NoGuestMounts,
            Check::NoGuestAgent,
            Check::SudoNeedsPassword
        ]
    );
    let msg = err.to_string();
    for text in [
        "q-test is not isolated",
        "egress firewall loaded",
        "mounted: /Users",
        "SSH_AUTH_SOCK=",
        "sudo runs without a password",
    ] {
        assert!(msg.contains(text), "{text:?} not in:\n{msg}");
    }
}

#[test]
fn a_firewall_without_dns_rules_is_rejected() {
    let engine = FakeEngine::new()
        .respond(Response::List(vec![instance("Running", &our_config())]))
        .respond(exec(0, "table inet quarantine_fw {\n}\n"))
        .respond(exec(1, ""))
        .respond(exec(1, ""));
    let report = policy::inspect(&engine, &name(), Role::Base).unwrap();
    assert!(
        matches!(outcome(&report.findings, Check::FirewallLoaded), Outcome::Fail(why) if why.contains("DNS"))
    );
}

#[test]
fn a_stopped_vm_cannot_be_checked() {
    let engine =
        FakeEngine::new().respond(Response::List(vec![instance("Stopped", &our_config())]));
    let err = policy::inspect(&engine, &name(), Role::Sandbox).unwrap_err();
    assert!(matches!(err, Error::NotRunning { .. }), "{err:?}");
    assert!(err.to_string().contains("not running"));
}

/// Runs the guest checks of a sandbox with the given four answers.
fn sandbox_with(
    firewall: Response,
    mounts: Response,
    agent: Response,
    sudo: Response,
) -> policy::Report {
    let engine = FakeEngine::new()
        .respond(Response::List(vec![instance("Running", &our_config())]))
        .respond(firewall)
        .respond(mounts)
        .respond(agent)
        .respond(sudo);
    policy::inspect(&engine, &name(), Role::Sandbox).unwrap()
}

fn failed_because(report: &policy::Report, check: Check, text: &str) {
    match outcome(&report.findings, check) {
        Outcome::Fail(why) => assert!(why.contains(text), "{check:?}: {why}"),
        Outcome::Pass => panic!("{check:?} passed, expected a failure containing {text:?}"),
    }
}

#[test]
fn broken_probes_fail_closed() {
    let report = sandbox_with(
        exec(0, FIREWALL_OK),
        exec_err(127, "", "findmnt: command not found"),
        exec_err(127, "", "printenv: command not found"),
        exec_err(1, "", "sudo: unable to resolve host"),
    );
    failed_because(&report, Check::NoGuestMounts, "could not check");
    failed_because(&report, Check::NoGuestAgent, "could not check");
    failed_because(&report, Check::SudoNeedsPassword, "could not check");
    assert_eq!(
        outcome(&report.findings, Check::FirewallLoaded),
        &Outcome::Pass
    );
}

#[test]
fn findmnt_errors_with_empty_output_are_not_a_pass() {
    let report = sandbox_with(
        exec(0, FIREWALL_OK),
        exec_err(1, "", "findmnt: unknown filesystem type"),
        exec(1, ""),
        sudo_refuses(),
    );
    failed_because(&report, Check::NoGuestMounts, "unknown filesystem type");
}

#[test]
fn the_firewall_must_allow_the_configured_resolvers_and_block_the_lan() {
    let missing_resolver = FIREWALL_OK.replace("9.9.9.9", "8.8.8.8");
    let report = sandbox_with(
        exec(0, &missing_resolver),
        exec(1, ""),
        exec(1, ""),
        sudo_refuses(),
    );
    failed_because(&report, Check::FirewallLoaded, "9.9.9.9 is not allowed");

    let no_lan_block =
        FIREWALL_OK.replace("\t\tip daddr { 10.0.0.0/8, 192.168.0.0/16 } reject\n", "");
    let report = sandbox_with(
        exec(0, &no_lan_block),
        exec(1, ""),
        exec(1, ""),
        sudo_refuses(),
    );
    failed_because(
        &report,
        Check::FirewallLoaded,
        "local-network block is missing",
    );
}

#[test]
fn without_block_lan_the_lan_rules_are_not_required() {
    let mut config = our_config();
    set(&mut config, "/param/QUARANTINE_BLOCK_LAN", json!("false"));
    let rules = FIREWALL_OK.replace("\t\tip daddr { 10.0.0.0/8, 192.168.0.0/16 } reject\n", "");
    let engine = FakeEngine::new()
        .respond(Response::List(vec![instance("Running", &config)]))
        .respond(exec(0, &rules))
        .respond(exec(1, ""))
        .respond(exec(1, ""))
        .respond(sudo_refuses());
    let report = policy::ensure_isolated(&engine, &name(), Role::Sandbox).unwrap();
    assert!(report.is_isolated());
}

#[test]
fn a_vm_without_recorded_firewall_settings_fails() {
    let mut config = our_config();
    config.as_object_mut().unwrap().remove("param");
    let engine = FakeEngine::new()
        .respond(Response::List(vec![instance("Running", &config)]))
        .respond(exec(0, FIREWALL_OK))
        .respond(exec(1, ""))
        .respond(exec(1, ""));
    let report = policy::inspect(&engine, &name(), Role::Base).unwrap();
    failed_because(&report, Check::FirewallLoaded, "expected firewall settings");
}

#[test]
fn sudo_rs_refusal_also_counts_as_a_password() {
    let report = sandbox_with(
        exec(0, FIREWALL_OK),
        exec(1, ""),
        exec(1, ""),
        exec_err(1, "", "sudo: interactive authentication is required"),
    );
    assert_eq!(
        outcome(&report.findings, Check::SudoNeedsPassword),
        &Outcome::Pass
    );
}
