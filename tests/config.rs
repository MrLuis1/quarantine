//! Configuration loading, parsing and validation through the public API.

use std::ffi::OsStr;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use quarantine::config::{self, Config, Error, HostLimits, NvimExtra, Shell};

/// A mutation of the default config, the expected `key = value` and the expected range.
type LimitCase = (fn(&mut Config), &'static str, &'static str);

const HOST: HostLimits = HostLimits {
    cpus: 8,
    memory_gib: 16,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/config")
        .join(name)
}

fn origin() -> PathBuf {
    PathBuf::from("/cfg/config.toml")
}

/// Parses `source`, expecting a parse error, and returns its rendered message.
fn parse_error(source: &str) -> (usize, String) {
    match Config::parse(source, &origin()) {
        Err(err @ Error::Parse { line, .. }) => (line, err.to_string()),
        other => panic!("expected a parse error, got {other:?}"),
    }
}

fn invalid(config: &Config) -> String {
    match config.validate(&HOST, &origin()) {
        Err(err @ Error::Invalid { .. }) => err.to_string(),
        other => panic!("expected an invalid-value error, got {other:?}"),
    }
}

#[test]
fn missing_file_yields_validated_defaults() {
    let config = config::load(&fixture("does-not-exist.toml"), &HOST).unwrap();
    assert_eq!(config, Config::default());
    assert_eq!(
        (config.vm.cpus, config.vm.memory_gib, config.vm.disk_gib),
        (4, 6, 40)
    );
    assert!(config.network.block_lan);
    let dns: Vec<IpAddr> = vec!["1.1.1.1".parse().unwrap(), "9.9.9.9".parse().unwrap()];
    assert_eq!(config.network.dns, dns);
    assert!(config.tools.node && config.tools.python && config.tools.docker);
    let p = &config.personal;
    assert!(!p.neovim && !p.starship && !p.clipboard && p.nvim_extras.is_empty());
    assert_eq!(p.shell, Shell::Bash);
}

#[test]
fn full_file_is_loaded() {
    let config = config::load(&fixture("full.toml"), &HOST).unwrap();
    assert_eq!(
        (config.vm.cpus, config.vm.memory_gib, config.vm.disk_gib),
        (2, 4, 60)
    );
    assert!(!config.network.block_lan);
    assert_eq!(
        config.network.dns,
        vec!["8.8.8.8".parse::<IpAddr>().unwrap()]
    );
    assert!(config.tools.node && !config.tools.python && !config.tools.docker);
    let p = &config.personal;
    assert!(p.neovim && p.starship && p.clipboard);
    assert_eq!(p.shell, Shell::Zsh);
    let extras: Vec<&str> = p.nvim_extras.iter().map(NvimExtra::as_str).collect();
    assert_eq!(extras, ["lang.typescript", "lang.angular"]);
}

#[test]
fn partial_file_keeps_other_defaults() {
    let config = config::load(&fixture("partial.toml"), &HOST).unwrap();
    let mut expected = Config::default();
    expected.vm.memory_gib = 8;
    expected.personal.shell = Shell::Zsh;
    assert_eq!(config, expected);
}

#[test]
fn unknown_top_level_key_is_rejected_with_location() {
    let (line, msg) = parse_error("[vm]\ncpus = 2\n\n[mounts]\nhome = true\n");
    assert_eq!(line, 4);
    assert!(msg.contains("/cfg/config.toml:4:"), "{msg}");
    assert!(msg.contains("mounts"), "{msg}");
}

#[test]
fn unknown_nested_key_is_rejected_with_location() {
    let (line, msg) = parse_error("[vm]\ncpus = 2\nforward_agent = true\n");
    assert_eq!(line, 3);
    assert!(msg.contains("/cfg/config.toml:3:"), "{msg}");
    assert!(msg.contains("forward_agent"), "{msg}");
}

#[test]
fn wrong_type_is_rejected_with_the_offending_line() {
    let (line, msg) = parse_error("[vm]\ncpus = \"four\"\n");
    assert_eq!(line, 2);
    assert!(msg.contains("cpus = \"four\""), "{msg}");
}

#[test]
fn invalid_shell_is_rejected() {
    let (line, msg) = parse_error("[personal]\nshell = \"fish\"\n");
    assert_eq!(line, 2);
    assert!(msg.contains("fish"), "{msg}");
}

#[test]
fn invalid_nvim_extra_is_rejected() {
    let (line, msg) = parse_error("[personal]\nnvim_extras = [\"lang.ok\", \"Bad Extra;rm\"]\n");
    assert_eq!(line, 2);
    assert!(msg.contains("Bad Extra;rm"), "{msg}");
}

#[test]
fn invalid_dns_is_rejected() {
    let (line, msg) = parse_error("[network]\ndns = [\"not-an-ip\"]\n");
    assert_eq!(line, 2);
    assert!(msg.contains("not-an-ip"), "{msg}");
}

#[test]
fn syntax_error_is_reported_with_location() {
    let (line, msg) = parse_error("[vm]\ncpus = = 2\n");
    assert_eq!(line, 2);
    assert!(msg.contains("/cfg/config.toml:2:"), "{msg}");
}

#[test]
fn empty_dns_list_is_invalid() {
    let mut config = Config::default();
    config.network.dns.clear();
    assert!(invalid(&config).contains("network.dns"));
}

#[test]
fn vm_limits_are_enforced_against_the_host() {
    let cases: [LimitCase; 6] = [
        (|c| c.vm.cpus = 0, "vm.cpus = 0", "between 1 and 8"),
        (|c| c.vm.cpus = 9, "vm.cpus = 9", "between 1 and 8"),
        (
            |c| c.vm.memory_gib = 1,
            "vm.memory_gib = 1",
            "between 2 and 16",
        ),
        (
            |c| c.vm.memory_gib = 17,
            "vm.memory_gib = 17",
            "between 2 and 16",
        ),
        (
            |c| c.vm.disk_gib = 5,
            "vm.disk_gib = 5",
            "between 10 and 500",
        ),
        (
            |c| c.vm.disk_gib = 600,
            "vm.disk_gib = 600",
            "between 10 and 500",
        ),
    ];
    for (mutate, key_value, range) in cases {
        let mut config = Config::default();
        mutate(&mut config);
        let msg = invalid(&config);
        assert!(msg.contains(key_value) && msg.contains(range), "{msg}");
    }
}

#[test]
fn limits_at_the_boundaries_are_accepted() {
    let mut config = Config::default();
    config.vm.cpus = 8;
    config.vm.memory_gib = 16;
    config.vm.disk_gib = 500;
    config.validate(&HOST, &origin()).unwrap();
    config.vm.cpus = 1;
    config.vm.memory_gib = 2;
    config.vm.disk_gib = 10;
    config.validate(&HOST, &origin()).unwrap();
}

#[test]
fn defaults_larger_than_a_small_host_are_reported() {
    let tiny = HostLimits {
        cpus: 2,
        memory_gib: 4,
    };
    let err = config::load(&fixture("does-not-exist.toml"), &tiny).unwrap_err();
    assert!(err.to_string().contains("vm.cpus = 4"), "{err}");
}

#[test]
fn default_path_prefers_absolute_xdg_config_home() {
    let path = config::default_path(Some(OsStr::new("/xdg")), Some(OsStr::new("/home/u"))).unwrap();
    assert_eq!(path, Path::new("/xdg/quarantine/config.toml"));
}

#[test]
fn default_path_ignores_empty_or_relative_xdg_config_home() {
    for xdg in ["", "relative/dir"] {
        let path =
            config::default_path(Some(OsStr::new(xdg)), Some(OsStr::new("/home/u"))).unwrap();
        assert_eq!(path, Path::new("/home/u/.config/quarantine/config.toml"));
    }
}

#[test]
fn default_path_requires_home_without_xdg() {
    assert!(matches!(
        config::default_path(None, None),
        Err(Error::NoHome)
    ));
    assert!(matches!(
        config::default_path(None, Some(OsStr::new(""))),
        Err(Error::NoHome)
    ));
}

#[test]
fn host_limits_are_detected_on_this_machine() {
    let host = HostLimits::detect().unwrap();
    assert!(host.cpus >= 1);
    assert!(host.memory_gib >= 1);
}

#[test]
fn unusable_dns_resolvers_are_invalid() {
    for ip in ["127.0.0.1", "0.0.0.0", "224.0.0.1", "::1"] {
        let mut config = Config::default();
        config.network.dns = vec![ip.parse().unwrap()];
        let msg = invalid(&config);
        assert!(
            msg.contains(ip) && msg.contains("not a usable resolver"),
            "{msg}"
        );
    }
}

#[test]
fn local_dns_resolvers_depend_on_block_lan() {
    for ip in [
        "192.168.1.1",
        "10.0.0.53",
        "172.16.0.1",
        "169.254.1.1",
        "100.64.0.1",
        "fd00::1",
    ] {
        let mut config = Config::default();
        config.network.dns = vec![ip.parse().unwrap()];
        let msg = invalid(&config);
        assert!(msg.contains(ip) && msg.contains("block_lan"), "{msg}");
        config.network.block_lan = false;
        config.validate(&HOST, &origin()).unwrap();
    }
}

#[test]
fn duplicates_are_invalid() {
    let mut config = Config::default();
    config.network.dns = vec!["1.1.1.1".parse().unwrap(), "1.1.1.1".parse().unwrap()];
    assert!(invalid(&config).contains("listed twice"));
    let parsed = Config::parse(
        "[personal]\nnvim_extras = [\"lang.go\", \"lang.go\"]\n",
        &origin(),
    )
    .unwrap();
    let msg = invalid(&parsed);
    assert!(
        msg.contains("personal.nvim_extras") && msg.contains("listed twice"),
        "{msg}"
    );
}

#[test]
fn nvim_extra_rules_are_explained() {
    let (_, msg) = parse_error("[personal]\nnvim_extras = [\"1lang\"]\n");
    assert!(msg.contains("start with a lowercase letter"), "{msg}");
    let long = format!("[personal]\nnvim_extras = [\"{}\"]\n", "a".repeat(101));
    let (_, msg) = parse_error(&long);
    assert!(msg.contains("at most 100"), "{msg}");
}

#[test]
fn unreadable_file_is_an_error_not_defaults() {
    // A directory exists but cannot be read as a file: never fall back to defaults.
    let dir = fixture("");
    match config::load(&dir, &HOST) {
        Err(Error::Read { path, .. }) => assert_eq!(path, dir),
        other => panic!("expected a read error, got {other:?}"),
    }
}

#[test]
fn parse_error_columns_count_characters_not_bytes() {
    let (line, msg) = parse_error("# configuración\n[vm]\ncpus = \"ñ\"\n");
    assert_eq!(line, 3);
    assert!(msg.contains(":3:8:"), "{msg}");
}

#[test]
fn neovim_options_need_neovim() {
    let mut config = Config::default();
    config.personal.clipboard = true;
    assert!(invalid(&config).contains("personal.clipboard = true` needs `personal.neovim = true`"));
    let config = Config::parse("[personal]\nnvim_extras = [\"lang.go\"]\n", &origin()).unwrap();
    assert!(invalid(&config).contains("personal.nvim_extras"));
    let ok = Config::parse(
        "[personal]\nneovim = true\nclipboard = true\nnvim_extras = [\"lang.go\"]\n",
        &origin(),
    )
    .unwrap();
    ok.validate(&HOST, &origin()).unwrap();
}
