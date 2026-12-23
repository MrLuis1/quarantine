//! The rendered base template through the public API.

use std::process::{Command, Stdio};

use quarantine::config::Config;
use quarantine::template::{self, GUEST_USER, MINIMUM_LIMA_VERSION};
use serde_json::{Value, json};

fn rendered(config: &Config) -> Value {
    serde_json::from_str(&template::render(config)).expect("the template is valid JSON")
}

fn param<'a>(t: &'a Value, key: &str) -> &'a str {
    t["param"][key]
        .as_str()
        .unwrap_or_else(|| panic!("missing param {key}"))
}

/// A config with every configurable value changed from its default.
fn everything_changed() -> Config {
    Config::parse(
        "[vm]\ncpus = 2\nmemory_gib = 3\ndisk_gib = 20\n\
         [network]\nblock_lan = false\ndns = [\"8.8.8.8\", \"2606:4700:4700::1111\"]\n\
         [tools]\nnode = false\npython = false\ndocker = false\n\
         [personal]\nneovim = true\nstarship = true\nshell = \"zsh\"\nclipboard = true\n",
        "test.toml".as_ref(),
    )
    .unwrap()
}

#[test]
fn isolation_settings_are_fixed_for_any_config() {
    for config in [Config::default(), everything_changed()] {
        let t = rendered(&config);
        assert_eq!(t["mounts"], json!([]));
        assert_eq!(t["containerd"], json!({ "system": false, "user": false }));
        assert_eq!(
            t["ssh"],
            json!({
                "forwardAgent": false,
                "forwardX11": false,
                "forwardX11Trusted": false,
                "loadDotSSHPubKeys": false,
            })
        );
        assert_eq!(
            t["portForwards"],
            json!([{ "guestIP": "0.0.0.0", "guestIPMustBeZero": false, "hostIP": "127.0.0.1" }])
        );
        assert_eq!(t["networkOpts"], json!({ "hostLoopback": false }));
        assert_eq!(t["propagateProxyEnv"], json!(false));
        assert_eq!(t["hostResolver"], json!({ "enabled": false }));
        assert_eq!(t["user"], json!({ "name": GUEST_USER }));
        assert_eq!(t["minimumLimaVersion"], json!(MINIMUM_LIMA_VERSION));
        assert_eq!(t["vmType"], json!("vz"));
    }
}

#[test]
fn defaults_are_rendered() {
    let t = rendered(&Config::default());
    assert_eq!(
        (t["cpus"].clone(), t["memory"].clone(), t["disk"].clone()),
        (json!(4), json!("6GiB"), json!("40GiB"))
    );
    assert_eq!(t["dns"], json!(["1.1.1.1", "9.9.9.9"]));
    assert_eq!(param(&t, "QUARANTINE_BLOCK_LAN"), "true");
    assert_eq!(param(&t, "QUARANTINE_DNS_V4"), "1.1.1.1 9.9.9.9");
    assert_eq!(param(&t, "QUARANTINE_DNS_V6"), "");
    for tool in ["QUARANTINE_NODE", "QUARANTINE_PYTHON", "QUARANTINE_DOCKER"] {
        assert_eq!(param(&t, tool), "true", "{tool}");
    }
    assert_eq!(param(&t, "QUARANTINE_USER"), GUEST_USER);
}

#[test]
fn config_values_are_rendered() {
    let t = rendered(&everything_changed());
    assert_eq!(
        (t["cpus"].clone(), t["memory"].clone(), t["disk"].clone()),
        (json!(2), json!("3GiB"), json!("20GiB"))
    );
    assert_eq!(t["dns"], json!(["8.8.8.8", "2606:4700:4700::1111"]));
    assert_eq!(param(&t, "QUARANTINE_BLOCK_LAN"), "false");
    assert_eq!(param(&t, "QUARANTINE_DNS_V4"), "8.8.8.8");
    assert_eq!(param(&t, "QUARANTINE_DNS_V6"), "2606:4700:4700::1111");
    for tool in ["QUARANTINE_NODE", "QUARANTINE_PYTHON", "QUARANTINE_DOCKER"] {
        assert_eq!(param(&t, tool), "false", "{tool}");
    }
}

#[test]
fn provisioning_runs_firewall_and_sudo_policy_before_anything_else() {
    let t = rendered(&Config::default());
    let provision = t["provision"].as_array().unwrap();
    let modes: Vec<&str> = provision
        .iter()
        .map(|p| p["mode"].as_str().unwrap())
        .collect();
    assert_eq!(modes, ["system", "system", "system", "user"]);
    let script = |i: usize| provision[i]["script"].as_str().unwrap();
    assert!(script(0).contains("table inet quarantine_fw"));
    assert!(script(1).contains("timestamp_timeout=0"));
    assert!(script(2).contains("/var/lib/quarantine/system-done"));
}

#[test]
fn personal_settings_are_recorded_but_change_no_isolation_setting() {
    let default = rendered(&Config::default());
    assert_eq!(
        param(&default, "QUARANTINE_PERSONAL"),
        "neovim=false starship=false shell=bash clipboard=false extras="
    );

    let mut personal = Config::default();
    personal.personal = Config::parse(
        "[personal]\nneovim = true\nstarship = true\nshell = \"zsh\"\nclipboard = true\n\
         nvim_extras = [\"lang.typescript\", \"lang.angular\"]\n",
        "test.toml".as_ref(),
    )
    .unwrap()
    .personal;
    let changed = rendered(&personal);
    assert_eq!(
        param(&changed, "QUARANTINE_PERSONAL"),
        "neovim=true starship=true shell=zsh clipboard=true extras=lang.typescript+lang.angular"
    );
    // Everything except the recorded fingerprint is identical.
    let mut a = default.clone();
    let mut b = changed.clone();
    a["param"]["QUARANTINE_PERSONAL"] = Value::Null;
    b["param"]["QUARANTINE_PERSONAL"] = Value::Null;
    assert_eq!(a, b);
}

/// Validates the rendered template with the real Lima (`limactl validate`, read-only).
/// Ignored by default because CI runners do not have Lima installed.
#[test]
#[ignore = "needs Lima installed (limactl validate)"]
fn real_lima_accepts_the_template() {
    let dir = std::env::temp_dir().join(format!("quarantine-template-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, config) in [
        ("default", Config::default()),
        ("changed", everything_changed()),
    ] {
        let path = dir.join(format!("{name}.yaml"));
        std::fs::write(&path, template::render(&config)).unwrap();
        let out = Command::new("limactl")
            .arg("validate")
            .arg(&path)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Renders the firewall ruleset on the host by running the real script in print mode.
fn firewall_rules(block_lan: bool, dns_v4: &str, dns_v6: &str) -> String {
    use std::io::Write as _;
    let vars = [
        ("QUARANTINE_FIREWALL_PRINT", "1"),
        (
            "PARAM_QUARANTINE_BLOCK_LAN",
            if block_lan { "true" } else { "false" },
        ),
        ("PARAM_QUARANTINE_DNS_V4", dns_v4),
        ("PARAM_QUARANTINE_DNS_V6", dns_v6),
    ];
    let mut child = Command::new("bash")
        .arg("-s")
        .envs(vars)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(template::FIREWALL_SCRIPT.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn position(rules: &str, needle: &str) -> usize {
    rules
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle:?} in:\n{rules}"))
}

#[test]
fn firewall_blocks_lan_and_restricts_dns_in_order() {
    let rules = firewall_rules(true, "1.1.1.1 9.9.9.9", "");
    let dns_ok = position(&rules, "ip daddr { 1.1.1.1,9.9.9.9 } udp dport 53 accept");
    let dns_reject = position(&rules, "udp dport 53 reject");
    let lan_reject = position(&rules, "192.168.0.0/16");
    assert!(dns_ok < dns_reject && dns_reject < lan_reject, "{rules}");
    assert!(rules.contains("ip6 daddr { fc00::/7, fe80::/10, ff00::/8 } reject"));
    assert!(
        !rules.contains("ip6 daddr {  }") && !rules.contains("ip daddr {  }"),
        "{rules}"
    );
}

#[test]
fn firewall_without_block_lan_still_restricts_dns() {
    let rules = firewall_rules(false, "1.1.1.1", "");
    assert!(
        rules.contains("ip daddr { 1.1.1.1 } tcp dport 53 accept"),
        "{rules}"
    );
    assert!(rules.contains("udp dport 53 reject") && rules.contains("tcp dport 53 reject"));
    assert!(
        !rules.contains("192.168.0.0/16") && !rules.contains("fc00::/7"),
        "{rules}"
    );
}

#[test]
fn firewall_handles_ipv6_only_resolvers() {
    let rules = firewall_rules(true, "", "2606:4700:4700::1111");
    assert!(
        rules.contains("ip6 daddr { 2606:4700:4700::1111 } udp dport 53 accept"),
        "{rules}"
    );
    assert!(!rules.contains("ip daddr {  }"), "{rules}");
}

#[test]
fn readiness_probe_fails_fast_on_provisioning_failure() {
    let t = rendered(&Config::default());
    let probe = t["probes"][0]["script"].as_str().unwrap();
    let failed = position(probe, "system-failed");
    let done = position(probe, "system-done");
    assert!(
        failed < done,
        "the failure marker must be checked first:\n{probe}"
    );
}
