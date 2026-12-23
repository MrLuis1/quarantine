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
fn personal_settings_do_not_reach_the_base_template_yet() {
    // T8 adds the personal setup; until then it must not change the template.
    let mut personal = Config::default();
    personal.personal = everything_changed().personal;
    assert_eq!(
        template::render(&personal),
        template::render(&Config::default())
    );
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
