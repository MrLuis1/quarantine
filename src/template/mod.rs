//! The hardened Lima template for the base VM.
//!
//! The template is built from typed values and emitted as JSON (every JSON document is valid
//! YAML, which is what Lima reads). Configuration values reach the guest scripts only as Lima
//! params (`$PARAM_*` environment variables), never by splicing text into a script.
//!
//! The isolation settings are fixed here and cannot be changed by the configuration:
//! no host mounts, no SSH agent or X11 forwarding, no host public keys, guest ports bound to
//! `127.0.0.1` only, the host loopback unreachable, no host resolver, no proxy propagation,
//! no containerd, an anonymous guest user and `sudo` gated by a per-sandbox password.

use std::net::IpAddr;

use serde_json::{Value, json};

use crate::config::Config;

/// Name of the user inside every VM.
pub const GUEST_USER: &str = "quarantine";

/// Oldest Lima release that supports every setting used here (`networkOpts.hostLoopback`).
pub const MINIMUM_LIMA_VERSION: &str = "2.3.0";

/// nftables table created by the egress firewall.
pub const FIREWALL_TABLE: &str = "quarantine_fw";

/// The egress firewall script, exposed so tests can render its ruleset on the host.
pub const FIREWALL_SCRIPT: &str = include_str!("scripts/firewall.sh");

const SUDO_POLICY_SCRIPT: &str = include_str!("scripts/sudo-policy.sh");
const SYSTEM_SCRIPT: &str = include_str!("scripts/system.sh");
const USER_SCRIPT: &str = include_str!("scripts/user.sh");
const PROBE_SCRIPT: &str = include_str!("scripts/probe.sh");

/// Renders the base VM template for `config` as a JSON document Lima accepts as YAML.
#[must_use]
pub fn render(config: &Config) -> String {
    let template = json!({
        "minimumLimaVersion": MINIMUM_LIMA_VERSION,
        "base": ["template:_images/ubuntu-lts"],
        "vmType": "vz",
        "cpus": config.vm.cpus,
        "memory": format!("{}GiB", config.vm.memory_gib),
        "disk": format!("{}GiB", config.vm.disk_gib),

        // Isolation: fixed, not configurable.
        "mounts": [],
        "containerd": { "system": false, "user": false },
        "ssh": {
            "forwardAgent": false,
            "forwardX11": false,
            "forwardX11Trusted": false,
            "loadDotSSHPubKeys": false,
        },
        "portForwards": [
            { "guestIP": "0.0.0.0", "guestIPMustBeZero": false, "hostIP": "127.0.0.1" },
        ],
        "networkOpts": { "hostLoopback": false },
        "propagateProxyEnv": false,
        "hostResolver": { "enabled": false },
        "user": { "name": GUEST_USER },

        "dns": config.network.dns,
        "param": params(config),
        "provision": [
            { "mode": "system", "script": FIREWALL_SCRIPT },
            { "mode": "system", "script": SUDO_POLICY_SCRIPT },
            { "mode": "system", "script": SYSTEM_SCRIPT },
            { "mode": "user", "script": USER_SCRIPT },
        ],
        "probes": [{
            "script": PROBE_SCRIPT,
            "hint": "See /var/log/cloud-init-output.log in the guest",
        }],
    });
    format!("{template:#}\n")
}

/// Lima params consumed by the scripts as `$PARAM_<key>`. Values are booleans, the fixed user
/// name and validated IP addresses only, so they cannot carry shell syntax.
fn params(config: &Config) -> Value {
    let flag = |on: bool| if on { "true" } else { "false" };
    let (v4, v6): (Vec<&IpAddr>, Vec<&IpAddr>) =
        config.network.dns.iter().partition(|ip| ip.is_ipv4());
    let join = |ips: Vec<&IpAddr>| {
        ips.iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" ")
    };
    json!({
        "QUARANTINE_USER": GUEST_USER,
        "QUARANTINE_BLOCK_LAN": flag(config.network.block_lan),
        "QUARANTINE_DNS_V4": join(v4),
        "QUARANTINE_DNS_V6": join(v6),
        "QUARANTINE_NODE": flag(config.tools.node),
        "QUARANTINE_PYTHON": flag(config.tools.python),
        "QUARANTINE_DOCKER": flag(config.tools.docker),
        // Records the personal setup the base was built with (user.sh stores it in the guest),
        // so `doctor` can tell when it no longer matches the configuration.
        "QUARANTINE_PERSONAL": personal_fingerprint(config),
    })
}

/// `neovim=true starship=false shell=zsh clipboard=true extras=lang.go+lang.rust`. Extra names are
/// validated (`[a-z0-9._-]`), so the value stays free of shell syntax.
fn personal_fingerprint(config: &Config) -> String {
    let p = &config.personal;
    let shell = match p.shell {
        crate::config::Shell::Bash => "bash",
        crate::config::Shell::Zsh => "zsh",
    };
    let extras: Vec<&str> = p
        .nvim_extras
        .iter()
        .map(crate::config::NvimExtra::as_str)
        .collect();
    format!(
        "neovim={} starship={} shell={shell} clipboard={} extras={}",
        p.neovim,
        p.starship,
        p.clipboard,
        extras.join("+")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(config: &Config) -> Value {
        serde_json::from_str(&render(config)).unwrap()
    }

    #[test]
    fn scripts_contain_no_lima_template_syntax() {
        // Lima runs scripts through Go templates; `{{` would be interpreted.
        for script in [
            FIREWALL_SCRIPT,
            SUDO_POLICY_SCRIPT,
            SYSTEM_SCRIPT,
            USER_SCRIPT,
        ] {
            assert!(!script.contains("{{"), "script contains Go template syntax");
        }
    }

    #[test]
    fn params_are_booleans_user_and_addresses_only() {
        let t = rendered(&Config::default());
        let params = t["param"].as_object().unwrap();
        for (key, value) in params {
            let value = value.as_str().unwrap();
            assert!(
                value.chars().all(|c| c.is_ascii_alphanumeric()
                    || matches!(c, '.' | ':' | ' ' | '=' | '+' | '_' | '-')),
                "{key} = {value:?}"
            );
        }
    }
}
