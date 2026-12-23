//! Commands through the public API with a scripted engine and prompt (no real VMs).
#![cfg(feature = "testing")]

use std::cell::Cell;
use std::io;

use quarantine::commands::{self, Error};
use quarantine::lima::fake::{Call, FakeEngine, Response};
use quarantine::lima::{Instance, InstanceName, parse_list_json};
use quarantine::ui::{Prompt, Ui};

fn instance(name: &str, status: &str) -> Instance {
    let line = format!(r#"{{"name":"{name}","status":"{status}","dir":"/tmp/{name}"}}"#);
    parse_list_json(&line).unwrap().remove(0)
}

fn listed(instances: &[(&str, &str)]) -> Response {
    Response::List(instances.iter().map(|(n, s)| instance(n, s)).collect())
}

fn iname(s: &str) -> InstanceName {
    InstanceName::new(s).unwrap()
}

/// A prompt that answers a fixed value and counts how often it was asked.
struct Answer {
    yes: bool,
    asked: Cell<u32>,
}

impl Answer {
    fn new(yes: bool) -> Self {
        Self {
            yes,
            asked: Cell::new(0),
        }
    }
}

impl Prompt for Answer {
    fn confirm(&self, _question: &str) -> io::Result<bool> {
        self.asked.set(self.asked.get() + 1);
        Ok(self.yes)
    }

    fn password(&self, _prompt: &str) -> io::Result<String> {
        Err(io::Error::other("no password expected in this test"))
    }
}

fn list_output(engine: &FakeEngine) -> String {
    let mut out = Vec::new();
    commands::list(engine, &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn list_shows_only_quarantine_vms_with_the_base_last() {
    let engine = FakeEngine::new().respond(listed(&[
        ("quarantine-base", "Stopped"),
        ("other-vm", "Running"),
        ("quarantine-zeta", "Running"),
        ("quarantine-alpha", "Stopped"),
    ]));
    let out = list_output(&engine);
    assert_eq!(
        out,
        "NAME   STATUS\nalpha  stopped\nzeta   running\nbase   stopped  (base)\n"
    );
}

#[test]
fn list_without_vms_explains_how_to_start() {
    let engine = FakeEngine::new().respond(listed(&[("other-vm", "Running")]));
    assert_eq!(
        list_output(&engine),
        "No VMs yet. Build the base with `quarantine init`.\n"
    );
}

#[test]
fn list_with_only_the_base_suggests_new() {
    let engine = FakeEngine::new().respond(listed(&[("quarantine-base", "Stopped")]));
    let out = list_output(&engine);
    assert!(out.contains("base  stopped  (base)"), "{out}");
    assert!(out.contains("quarantine new <https-url>"), "{out}");
}

#[test]
fn list_without_base_says_so() {
    let engine = FakeEngine::new().respond(listed(&[("quarantine-x", "Running")]));
    let out = list_output(&engine);
    assert!(
        out.contains("x     running") && out.contains("(no base VM: run `quarantine init`)"),
        "{out}"
    );
}

#[test]
fn stop_stops_a_running_sandbox() {
    let engine = FakeEngine::new()
        .respond(listed(&[("quarantine-x", "Running")]))
        .respond(Response::Unit);
    commands::stop(&engine, &Ui::new(), "x").unwrap();
    assert_eq!(engine.calls()[1], Call::Stop(iname("quarantine-x")));
}

#[test]
fn stop_of_a_stopped_sandbox_does_nothing() {
    let engine = FakeEngine::new().respond(listed(&[("quarantine-x", "Stopped")]));
    commands::stop(&engine, &Ui::new(), "x").unwrap();
    assert_eq!(engine.calls().len(), 1);
}

#[test]
fn unknown_sandbox_is_reported_by_name() {
    let engine = FakeEngine::new().respond(listed(&[]));
    let err = commands::stop(&engine, &Ui::new(), "nope").unwrap_err();
    assert!(matches!(err, Error::NotFound(_)));
    assert_eq!(
        err.to_string(),
        "there is no sandbox named \"nope\"; see `quarantine list`"
    );
}

#[test]
fn invalid_and_reserved_names_never_reach_the_engine() {
    for name in [
        "base",
        "",
        "Upper",
        "-x",
        "x-",
        "a b",
        "../etc",
        &"a".repeat(30),
    ] {
        let engine = FakeEngine::new();
        let err = commands::rm(&engine, &Ui::new(), &Answer::new(true), name, true).unwrap_err();
        assert!(
            matches!(err, Error::InvalidName { .. }),
            "{name:?}: {err:?}"
        );
        assert!(engine.calls().is_empty(), "{name:?} reached the engine");
    }
}

#[test]
fn rm_asks_and_deletes_on_yes() {
    let engine = FakeEngine::new()
        .respond(listed(&[("quarantine-x", "Stopped")]))
        .respond(Response::Unit);
    let prompt = Answer::new(true);
    commands::rm(&engine, &Ui::new(), &prompt, "x", false).unwrap();
    assert_eq!(prompt.asked.get(), 1);
    assert_eq!(engine.calls()[1], Call::Delete(iname("quarantine-x")));
}

#[test]
fn rm_declined_deletes_nothing() {
    let engine = FakeEngine::new().respond(listed(&[("quarantine-x", "Stopped")]));
    let err = commands::rm(&engine, &Ui::new(), &Answer::new(false), "x", false).unwrap_err();
    assert!(matches!(err, Error::Cancelled));
    assert_eq!(engine.calls().len(), 1, "nothing but the lookup");
}

#[test]
fn rm_with_yes_does_not_ask() {
    let engine = FakeEngine::new()
        .respond(listed(&[("quarantine-x", "Running")]))
        .respond(Response::Unit);
    let prompt = Answer::new(false);
    commands::rm(&engine, &Ui::new(), &prompt, "x", true).unwrap();
    assert_eq!(prompt.asked.get(), 0);
}

#[test]
fn rm_of_a_missing_sandbox_is_not_found_and_asks_nothing() {
    let engine = FakeEngine::new().respond(listed(&[]));
    let prompt = Answer::new(true);
    let err = commands::rm(&engine, &Ui::new(), &prompt, "ghost", false).unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    assert_eq!(prompt.asked.get(), 0);
}

#[test]
fn engine_failures_reach_the_caller() {
    let failure = || quarantine::lima::Error::CommandFailed {
        command: "limactl delete".to_owned(),
        code: Some(1),
        stderr: "boom".to_owned(),
    };
    let engine = FakeEngine::new()
        .respond(listed(&[("quarantine-x", "Stopped")]))
        .fail(failure());
    let err = commands::rm(&engine, &Ui::new(), &Answer::new(true), "x", true).unwrap_err();
    assert!(
        matches!(err, Error::Engine(_)) && err.to_string().contains("boom"),
        "{err}"
    );

    let engine = FakeEngine::new()
        .respond(listed(&[("quarantine-x", "Running")]))
        .fail(failure());
    let err = commands::stop(&engine, &Ui::new(), "x").unwrap_err();
    assert!(matches!(err, Error::Engine(_)), "{err:?}");

    let engine = FakeEngine::new().fail(failure());
    let err = commands::list(&engine, &mut Vec::new()).unwrap_err();
    assert!(matches!(err, Error::Engine(_)), "{err:?}");
}

mod init {
    use super::*;
    use quarantine::config::Config;
    use quarantine::lima::{ExecOutput, Version};
    use quarantine::template;

    const FIREWALL_OK: &str = "table inet quarantine_fw {\n\t\tip daddr { 1.1.1.1, 9.9.9.9 } udp dport 53 accept\n\t\tudp dport 53 reject\n\t\ttcp dport 53 reject\n\t\tip daddr { 192.168.0.0/16 } reject\n}\n";

    fn exec(code: i32, stdout: &str) -> Response {
        Response::Exec(ExecOutput {
            code: Some(code),
            stdout: stdout.into(),
            stderr: Vec::new(),
        })
    }

    fn running_base() -> Response {
        let config: serde_json::Value =
            serde_json::from_str(&template::render(&Config::default())).unwrap();
        let line = serde_json::json!({ "name": "quarantine-base", "status": "Running", "dir": "/tmp/b", "config": config });
        Response::List(parse_list_json(&line.to_string()).unwrap())
    }

    fn version() -> Response {
        Response::Version(Version::parse("limactl version 2.3.1").unwrap())
    }

    /// Everything after the existence check, for a healthy first boot.
    fn healthy_build(engine: FakeEngine) -> FakeEngine {
        healthy_after_validate(engine.respond(Response::Unit)) // validate
    }

    /// Everything after the template validation (and an optional delete).
    fn healthy_after_validate(engine: FakeEngine) -> FakeEngine {
        engine
            .respond(Response::Unit) // create
            .respond(Response::Unit) // start
            .respond(exec(0, "")) // user provisioning finished
            .respond(running_base()) // policy: instance lookup
            .respond(exec(0, FIREWALL_OK))
            .respond(exec(1, "")) // findmnt: nothing mounted
            .respond(exec(1, "")) // printenv: no agent
            .respond(Response::Unit) // stop
    }

    #[test]
    fn builds_verifies_and_stops_the_base() {
        let engine = healthy_build(FakeEngine::new().respond(version()).respond(listed(&[])));
        commands::init(
            &engine,
            Ui::new(),
            &Config::default(),
            &commands::HostSetup::default(),
            false,
        )
        .unwrap();
        let calls = engine.calls();
        let created = calls.iter().find_map(|c| match c {
            Call::Create {
                name,
                template_yaml,
            } => Some((name.clone(), template_yaml.clone())),
            _ => None,
        });
        let (name, yaml) = created.expect("the base was created");
        assert_eq!(name, iname("quarantine-base"));
        assert!(yaml.contains("\"hostLoopback\": false"), "{yaml}");
        assert_eq!(calls.last(), Some(&Call::Stop(iname("quarantine-base"))));
        assert_eq!(engine.remaining(), 0);
    }

    #[test]
    fn personal_terminal_setup_is_applied_before_the_guard() {
        let mut config = Config::default();
        config.personal.shell = quarantine::config::Shell::Zsh;
        config.personal.starship = true;
        let host = commands::HostSetup {
            terminfo: Some(b"xterm-ghostty|ghostty,\n".to_vec()),
            starship_config: Some("/Users/me/.config/starship.toml".into()),
            ..commands::HostSetup::default()
        };
        let engine = FakeEngine::new()
            .respond(version())
            .respond(listed(&[]))
            .respond(Response::Unit) // validate
            .respond(Response::Unit) // create
            .respond(Response::Unit) // start
            .respond(exec(0, "")) // user provisioning finished
            .respond(exec(0, "")) // tic
            .respond(exec(0, "")) // install zsh
            .respond(exec(0, "")) // ~/.zshrc
            .respond(exec(0, "")) // ~/.zshenv
            .respond(exec(0, "")) // install starship
            .respond(exec(0, "")) // mkdir ~/.config
            .respond(exec(0, "/home/quarantine.guest")) // guest home
            .respond(Response::Unit) // copy starship.toml
            .respond(running_base())
            .respond(exec(0, FIREWALL_OK))
            .respond(exec(1, ""))
            .respond(exec(1, ""))
            .respond(Response::Unit); // stop
        commands::init(&engine, Ui::new(), &config, &host, false).unwrap();
        assert_eq!(engine.remaining(), 0);
        let calls = engine.calls();
        let tic = calls.iter().find_map(|c| match c {
            Call::Exec { argv, stdin, .. } if argv[0] == "tic" => Some(stdin.clone()),
            _ => None,
        });
        assert_eq!(tic, Some(Some(b"xterm-ghostty|ghostty,\n".to_vec())));
        let zshrc = calls.iter().find_map(|c| match c {
            Call::Exec { argv, stdin, .. } if argv.iter().any(|a| a.contains(".zshrc")) => {
                stdin.clone()
            }
            _ => None,
        });
        assert!(
            String::from_utf8(zshrc.unwrap())
                .unwrap()
                .contains("zsh-syntax-highlighting")
        );
        let copy = calls
            .iter()
            .position(|c| matches!(c, Call::CopyTo { .. }))
            .unwrap();
        let guard = calls.iter().position(|c| matches!(c, Call::Exec { argv, .. } if argv.iter().any(|a| a == "/usr/sbin/nft"))).unwrap();
        assert!(
            copy < guard,
            "personal setup must happen before the isolation check"
        );
    }

    #[test]
    fn neovim_matches_the_host_release_with_extras_and_clipboard() {
        let mut config = Config::default();
        config.personal.neovim = true;
        config.personal.clipboard = true;
        config.personal.nvim_extras = Config::parse(
            "[personal]\nneovim = true\nnvim_extras = [\"lang.typescript\"]\n",
            "t.toml".as_ref(),
        )
        .unwrap()
        .personal
        .nvim_extras;
        let host = commands::HostSetup {
            nvim_version: Some("v0.12.6".into()),
            nvim_config: Some("/Users/me/.config/nvim".into()),
            nvim_checksums: Some(checksums()),
            nvim_uses_lazy: true,
            nvim_uses_lazyvim: true,
            ..commands::HostSetup::default()
        };
        let engine = FakeEngine::new()
            .respond(version())
            .respond(listed(&[]))
            .respond(Response::Unit) // validate
            .respond(Response::Unit) // create
            .respond(Response::Unit) // start
            .respond(exec(0, "")) // user provisioning finished
            .respond(exec(0, "aarch64\n")) // uname -m
            .respond(exec(0, "")) // install nvim
            .respond(exec(0, "")) // mkdir ~/.config
            .respond(exec(0, "/home/quarantine.guest")) // home
            .respond(Response::Unit) // copy ~/.config/nvim
            .respond(exec(0, "")) // extras
            .respond(exec(0, "")) // clipboard file
            .respond(exec(0, "")) // load clipboard
            .respond(exec(0, "")) // Lazy restore
            .respond(running_base())
            .respond(exec(0, FIREWALL_OK))
            .respond(exec(1, ""))
            .respond(exec(1, ""))
            .respond(Response::Unit); // stop
        commands::init(&engine, Ui::new(), &config, &host, false).unwrap();
        assert_eq!(engine.remaining(), 0);
        let execs: Vec<(Vec<String>, Option<Vec<u8>>)> = engine
            .calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::Exec { argv, stdin, .. } => Some((argv, stdin)),
                _ => None,
            })
            .collect();
        let install = execs
            .iter()
            .find(|(a, _)| a.iter().any(|x| x.contains("neovim/releases")))
            .unwrap();
        assert_eq!(
            &install.0[install.0.len() - 3..],
            ["v0.12.6", "arm64", ARM64_SHA],
            "version, arch and checksum are arguments"
        );
        assert!(
            install.0[4].contains("sha256sum -c"),
            "the archive is verified before unpacking"
        );
        let extras = execs
            .iter()
            .find(|(a, _)| a.iter().any(|x| x.contains("jq --args")))
            .unwrap();
        assert_eq!(
            extras.0.last().unwrap(),
            "lazyvim.plugins.extras.lang.typescript"
        );
        let clipboard = execs
            .iter()
            .find(|(a, _)| a.iter().any(|x| x.contains("quarantine.lua")))
            .unwrap();
        assert!(
            String::from_utf8(clipboard.1.clone().unwrap())
                .unwrap()
                .contains("osc52")
        );
        let lazy = execs
            .iter()
            .find(|(a, _)| a.iter().any(|x| x.contains("Lazy!")))
            .unwrap();
        assert!(lazy.0[2].contains("Lazy! restore") && !lazy.0[2].contains("sync"));
        assert!(engine.calls().iter().any(|c| matches!(c, Call::CopyTo { guest_path, .. } if guest_path == "/home/quarantine.guest/.config/")));
    }

    #[test]
    fn extras_need_a_lazyvim_configuration_and_fail_before_touching_vms() {
        let mut config = Config::default();
        config.personal.neovim = true;
        config.personal.nvim_extras = Config::parse(
            "[personal]\nneovim = true\nnvim_extras = [\"lang.go\"]\n",
            "t.toml".as_ref(),
        )
        .unwrap()
        .personal
        .nvim_extras;
        let host = commands::HostSetup {
            nvim_version: Some("v0.12.6".into()),
            nvim_config: Some("/Users/me/.config/nvim".into()),
            nvim_checksums: Some(checksums()),
            ..commands::HostSetup::default()
        };
        let engine = FakeEngine::new().respond(version()).respond(listed(&[]));
        let err = commands::init(&engine, Ui::new(), &config, &host, false).unwrap_err();
        assert!(
            err.to_string()
                .contains("nvim_extras needs a LazyVim configuration"),
            "{err}"
        );
        assert_eq!(engine.calls().len(), 2, "nothing was created");
    }

    #[test]
    fn a_plain_neovim_configuration_is_copied_without_plugin_steps() {
        let mut config = Config::default();
        config.personal.neovim = true;
        let host = commands::HostSetup {
            nvim_version: Some("v0.12.6".into()),
            nvim_config: Some("/Users/me/.config/nvim".into()),
            nvim_checksums: Some(checksums()),
            ..commands::HostSetup::default()
        };
        let engine = FakeEngine::new()
            .respond(version())
            .respond(listed(&[]))
            .respond(Response::Unit)
            .respond(Response::Unit)
            .respond(Response::Unit)
            .respond(exec(0, ""))
            .respond(exec(0, "aarch64\n"))
            .respond(exec(0, ""))
            .respond(exec(0, ""))
            .respond(exec(0, "/home/quarantine.guest"))
            .respond(Response::Unit) // copy config
            .respond(running_base())
            .respond(exec(0, FIREWALL_OK))
            .respond(exec(1, ""))
            .respond(exec(1, ""))
            .respond(Response::Unit);
        commands::init(&engine, Ui::new(), &config, &host, false).unwrap();
        assert_eq!(engine.remaining(), 0);
        assert!(!format!("{:?}", engine.calls()).contains("Lazy!"));
    }

    const ARM64_SHA: &str = "8f1f64a0bdb97247034038c3823c6cbad5bdf9ecd5751b85494b71c3ee04c815";
    const X86_SHA: &str = "474430d53e6264f6d6dd18db42d6dc9df3a1b56ca9e88a325bbf860e1a811d87";

    fn checksums() -> commands::NvimChecksums {
        commands::NvimChecksums {
            arm64: ARM64_SHA.into(),
            x86_64: X86_SHA.into(),
        }
    }

    #[test]
    fn neovim_without_official_checksums_fails_before_touching_vms() {
        let host = commands::HostSetup {
            nvim_version: Some("v0.12.6".into()),
            nvim_config: Some("/Users/me/.config/nvim".into()),
            nvim_uses_lazy: true,
            ..commands::HostSetup::default()
        };
        let err = preflight_error(&host);
        assert!(
            err.contains("official checksums of Neovim v0.12.6"),
            "{err}"
        );
    }

    #[test]
    fn release_json_digests_are_read_and_validated() {
        let json = format!(
            r#"{{"assets":[{{"name":"nvim-linux-arm64.tar.gz","digest":"sha256:{ARM64_SHA}"}},
               {{"name":"nvim-linux-x86_64.tar.gz","digest":"sha256:{X86_SHA}"}},
               {{"name":"nvim-macos-arm64.tar.gz","digest":"sha256:{X86_SHA}"}}]}}"#
        );
        assert_eq!(
            commands::NvimChecksums::from_release_json(&json),
            Some(checksums())
        );
        let bad = json.replace(ARM64_SHA, "not-a-digest");
        assert_eq!(commands::NvimChecksums::from_release_json(&bad), None);
        let missing = r#"{"assets":[{"name":"nvim-linux-arm64.tar.gz","digest":"sha256:00"}]}"#;
        assert_eq!(commands::NvimChecksums::from_release_json(missing), None);
        assert_eq!(commands::NvimChecksums::from_release_json("not json"), None);
    }

    fn preflight_error(host: &commands::HostSetup) -> String {
        let mut config = Config::default();
        config.personal.neovim = true;
        let engine = FakeEngine::new().respond(version()).respond(listed(&[]));
        let err = commands::init(&engine, Ui::new(), &config, host, false).unwrap_err();
        assert_eq!(engine.calls().len(), 2, "nothing was created");
        err.to_string()
    }

    #[test]
    fn neovim_without_a_configuration_fails_before_touching_vms() {
        let host = commands::HostSetup {
            nvim_version: Some("v0.12.6".into()),
            ..commands::HostSetup::default()
        };
        assert!(
            preflight_error(&host).contains("its configuration (~/.config/nvim) was not found")
        );
    }

    #[test]
    fn lazyvim_without_a_lockfile_fails_before_touching_vms() {
        let host = commands::HostSetup {
            nvim_version: Some("v0.12.6".into()),
            nvim_config: Some("/Users/me/.config/nvim".into()),
            nvim_checksums: Some(checksums()),
            nvim_uses_lazyvim: true,
            ..commands::HostSetup::default()
        };
        let err = preflight_error(&host);
        assert!(
            err.contains("no lazy-lock.json") && err.contains("open nvim once"),
            "{err}"
        );
    }

    #[test]
    fn a_non_release_neovim_is_refused_before_touching_vms() {
        let host = commands::HostSetup {
            nvim_version: Some("v0.13.0-dev+1234".into()),
            nvim_config: Some("/Users/me/.config/nvim".into()),
            nvim_checksums: Some(checksums()),
            ..commands::HostSetup::default()
        };
        assert!(preflight_error(&host).contains("unexpected Neovim version"));
    }

    #[test]
    fn neovim_markers_are_detected_from_a_real_directory() {
        /// Removes the directory even when an assertion fails.
        struct TempDir(std::path::PathBuf);
        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let root = std::env::temp_dir().join(format!("quarantine-nvim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let _cleanup = TempDir(root.clone());
        let lazyvim = root.join("lazyvim");
        let plain = root.join("plain");
        std::fs::create_dir_all(&lazyvim).unwrap();
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::write(lazyvim.join("lazy-lock.json"), "{}").unwrap();
        std::fs::write(lazyvim.join("lazyvim.json"), "{}").unwrap();
        std::fs::write(plain.join("init.lua"), "").unwrap();

        let host = commands::HostSetup::with_neovim(Some("v0.12.6".into()), Some(&lazyvim));
        assert!(host.nvim_uses_lazy && host.nvim_uses_lazyvim);
        assert_eq!(host.nvim_config.as_deref(), Some(lazyvim.as_path()));

        let host = commands::HostSetup::with_neovim(None, Some(&plain));
        assert!(!host.nvim_uses_lazy && !host.nvim_uses_lazyvim && host.nvim_config.is_some());

        let host = commands::HostSetup::with_neovim(None, Some(&root.join("missing")));
        assert!(host.nvim_config.is_none());
    }

    #[test]
    fn a_failed_plugin_restore_fails_init() {
        let mut config = Config::default();
        config.personal.neovim = true;
        let host = commands::HostSetup {
            nvim_version: Some("v0.12.6".into()),
            nvim_config: Some("/Users/me/.config/nvim".into()),
            nvim_checksums: Some(checksums()),
            nvim_uses_lazy: true,
            nvim_uses_lazyvim: true,
            ..commands::HostSetup::default()
        };
        let engine = FakeEngine::new()
            .respond(version())
            .respond(listed(&[]))
            .respond(Response::Unit)
            .respond(Response::Unit)
            .respond(Response::Unit)
            .respond(exec(0, ""))
            .respond(exec(0, "x86_64\n"))
            .respond(exec(0, ""))
            .respond(exec(0, ""))
            .respond(exec(0, "/home/quarantine.guest"))
            .respond(Response::Unit)
            .respond(Response::Exec(ExecOutput {
                code: Some(1),
                stdout: Vec::new(),
                stderr: b"network down".to_vec(),
            }));
        let err = commands::init(&engine, Ui::new(), &config, &host, false).unwrap_err();
        assert!(
            err.to_string()
                .contains("could not restore your Neovim plugins")
                && err.to_string().contains("network down"),
            "{err}"
        );
        let install = engine.calls().into_iter().find_map(|c| match c {
            Call::Exec { argv, .. } if argv.iter().any(|a| a.contains("neovim/releases")) => {
                Some(argv)
            }
            _ => None,
        });
        let install = install.unwrap();
        assert_eq!(
            &install[install.len() - 2..],
            ["x86_64", X86_SHA],
            "Intel guests get the x86_64 build and its checksum"
        );
    }

    #[test]
    fn neovim_without_it_on_the_host_is_a_clear_error() {
        let mut config = Config::default();
        config.personal.neovim = true;
        let engine = FakeEngine::new().respond(version()).respond(listed(&[]));
        let err = commands::init(
            &engine,
            Ui::new(),
            &config,
            &commands::HostSetup::default(),
            false,
        )
        .unwrap_err();
        assert!(
            err.to_string()
                .contains("Neovim (`nvim --version`) was not found on this Mac"),
            "{err}"
        );
        assert_eq!(engine.calls().len(), 2, "nothing was created");
    }

    #[test]
    fn a_failed_personal_step_is_a_provisioning_error() {
        let mut config = Config::default();
        config.personal.starship = true;
        let engine = FakeEngine::new()
            .respond(version())
            .respond(listed(&[]))
            .respond(Response::Unit)
            .respond(Response::Unit)
            .respond(Response::Unit)
            .respond(exec(0, ""))
            .respond(Response::Exec(ExecOutput {
                code: Some(100),
                stdout: Vec::new(),
                stderr: b"E: Unable to locate package starship".to_vec(),
            }));
        let err = commands::init(
            &engine,
            Ui::new(),
            &config,
            &commands::HostSetup::default(),
            false,
        )
        .unwrap_err();
        assert!(
            err.to_string()
                .contains("could not install Starship: E: Unable to locate package starship"),
            "{err}"
        );
    }

    #[test]
    fn an_existing_base_is_kept_without_rebuild() {
        let engine = FakeEngine::new()
            .respond(version())
            .respond(listed(&[("quarantine-base", "Stopped")]));
        let err = commands::init(
            &engine,
            Ui::new(),
            &Config::default(),
            &commands::HostSetup::default(),
            false,
        )
        .unwrap_err();
        assert!(matches!(err, Error::BaseExists), "{err:?}");
        assert!(err.to_string().contains("quarantine init --rebuild"));
        assert_eq!(engine.calls().len(), 2, "nothing created or deleted");
    }

    #[test]
    fn rebuild_validates_then_deletes_the_old_base() {
        let engine = healthy_after_validate(
            FakeEngine::new()
                .respond(version())
                .respond(listed(&[("quarantine-base", "Stopped")]))
                .respond(Response::Unit) // validate
                .respond(Response::Unit), // delete
        );
        commands::init(
            &engine,
            Ui::new(),
            &Config::default(),
            &commands::HostSetup::default(),
            true,
        )
        .unwrap();
        assert!(matches!(engine.calls()[2], Call::Validate { .. }));
        assert_eq!(engine.calls()[3], Call::Delete(iname("quarantine-base")));
    }

    #[test]
    fn rebuild_with_an_invalid_template_keeps_the_old_base() {
        let engine = FakeEngine::new()
            .respond(version())
            .respond(listed(&[("quarantine-base", "Stopped")]))
            .fail(quarantine::lima::Error::CommandFailed {
                command: "limactl validate".into(),
                code: Some(1),
                stderr: "bad template".into(),
            });
        let err = commands::init(
            &engine,
            Ui::new(),
            &Config::default(),
            &commands::HostSetup::default(),
            true,
        )
        .unwrap_err();
        assert!(err.to_string().contains("bad template"), "{err}");
        assert!(
            !engine
                .calls()
                .contains(&Call::Delete(iname("quarantine-base")))
        );
    }

    #[test]
    fn a_failed_first_boot_explains_how_to_inspect_and_retry() {
        let engine = FakeEngine::new()
            .respond(version())
            .respond(listed(&[]))
            .respond(Response::Unit)
            .respond(Response::Unit)
            .fail(quarantine::lima::Error::CommandFailed {
                command: "limactl start".into(),
                code: Some(1),
                stderr: "probe failed".into(),
            });
        let err = commands::init(
            &engine,
            Ui::new(),
            &Config::default(),
            &commands::HostSetup::default(),
            false,
        )
        .unwrap_err();
        let msg = err.to_string();
        assert!(matches!(err, Error::Provisioning(_)), "{err:?}");
        assert!(
            msg.contains("cloud-init-output.log") && msg.contains("quarantine init --rebuild"),
            "{msg}"
        );
    }

    #[test]
    fn unfinished_user_setup_is_a_provisioning_error() {
        let engine = FakeEngine::new()
            .respond(version())
            .respond(listed(&[]))
            .respond(Response::Unit)
            .respond(Response::Unit)
            .respond(Response::Unit)
            .respond(exec(1, ""));
        let err = commands::init(
            &engine,
            Ui::new(),
            &Config::default(),
            &commands::HostSetup::default(),
            false,
        )
        .unwrap_err();
        assert!(err.to_string().contains("per-user setup"), "{err}");
    }

    #[test]
    fn a_base_that_is_not_isolated_is_refused_and_left_for_inspection() {
        let engine = FakeEngine::new()
            .respond(version())
            .respond(listed(&[]))
            .respond(Response::Unit)
            .respond(Response::Unit)
            .respond(Response::Unit)
            .respond(exec(0, ""))
            .respond(running_base())
            .respond(exec(1, "")) // firewall missing
            .respond(exec(1, ""))
            .respond(exec(1, ""));
        let err = commands::init(
            &engine,
            Ui::new(),
            &Config::default(),
            &commands::HostSetup::default(),
            false,
        )
        .unwrap_err();
        assert!(matches!(err, Error::Policy(_)), "{err:?}");
        assert!(err.to_string().contains("egress firewall loaded"), "{err}");
        assert!(
            !engine
                .calls()
                .contains(&Call::Stop(iname("quarantine-base")))
        );
    }

    #[test]
    fn an_old_lima_is_rejected_before_anything_is_created() {
        let engine = FakeEngine::new().respond(Response::Version(
            Version::parse("limactl version 2.2.0").unwrap(),
        ));
        let err = commands::init(
            &engine,
            Ui::new(),
            &Config::default(),
            &commands::HostSetup::default(),
            false,
        )
        .unwrap_err();
        assert!(err.to_string().contains("2.3.0"), "{err}");
        assert_eq!(engine.calls().len(), 1);
    }
}

mod repo_url {
    use quarantine::commands::RepoUrl;

    #[test]
    fn accepts_plain_https_repositories() {
        for (url, repo, name) in [
            (
                "https://github.com/octocat/Hello-World",
                "Hello-World",
                "hello-world",
            ),
            (
                "https://github.com/octocat/Hello-World.git",
                "Hello-World",
                "hello-world",
            ),
            (
                "https://gitlab.com/group/sub/My_Repo.git/",
                "My_Repo",
                "my-repo",
            ),
            ("https://example.org/~user/repo", "repo", "repo"),
        ] {
            let parsed = RepoUrl::parse(url).unwrap();
            assert_eq!(
                (parsed.repo(), parsed.default_name().as_str()),
                (repo, name),
                "{url}"
            );
        }
    }

    #[test]
    fn rejects_anything_a_shell_or_git_could_misread() {
        for url in [
            "http://github.com/a/b",
            "git@github.com:a/b.git",
            "ssh://github.com/a/b",
            "file:///etc/passwd",
            "https://github.com/a/b;curl evil|sh",
            "https://github.com/a/$(id)",
            "https://github.com/a/`id`",
            "https://github.com/a/b c",
            "https://github.com/a/b'",
            "https://github.com/a/b?x=1",
            "https://github.com/a/b#frag",
            "https://user:pass@github.com/a/b",
            "https://github.com:22/a/b",
            "https://github.com/a/../b",
            "https://github.com/a/-b",
            "https://github.com/",
            "https://-evil.com/a/b",
            "https://",
        ] {
            assert!(RepoUrl::parse(url).is_err(), "{url} was accepted");
        }
    }

    #[test]
    fn long_names_are_cut_to_a_valid_sandbox_name() {
        let parsed = RepoUrl::parse(&format!("https://github.com/a/{}", "x-".repeat(40))).unwrap();
        let name = parsed.default_name();
        assert!(
            name.len() <= quarantine::commands::MAX_NAME_LEN && !name.ends_with('-'),
            "{name}"
        );
    }
}

mod new_and_open {
    use super::*;
    use quarantine::commands::{NewOptions, PasswordSource};
    use quarantine::config::Config;
    use quarantine::lima::ExecOutput;
    use quarantine::template;
    use std::cell::RefCell;

    const PASSWORD: &str = "s3cret-pass";
    const HOME: &str = "/home/quarantine.guest";
    const FIREWALL_OK: &str = "table inet quarantine_fw {\n\t\tip daddr { 1.1.1.1, 9.9.9.9 } udp dport 53 accept\n\t\tudp dport 53 reject\n\t\ttcp dport 53 reject\n\t\tip daddr { 192.168.0.0/16 } reject\n}\n";

    fn exec(code: i32, stdout: &str) -> Response {
        Response::Exec(ExecOutput {
            code: Some(code),
            stdout: stdout.into(),
            stderr: Vec::new(),
        })
    }

    fn sudo_refuses() -> Response {
        Response::Exec(ExecOutput {
            code: Some(1),
            stdout: Vec::new(),
            stderr: b"sudo: a password is required".to_vec(),
        })
    }

    fn running(name: &str) -> Response {
        let config: serde_json::Value =
            serde_json::from_str(&template::render(&Config::default())).unwrap();
        let line = serde_json::json!({ "name": name, "status": "Running", "dir": "/tmp/x", "config": config });
        Response::List(parse_list_json(&line.to_string()).unwrap())
    }

    /// Answers password prompts from a queue.
    struct Passwords(RefCell<Vec<&'static str>>);

    impl Prompt for Passwords {
        fn confirm(&self, _: &str) -> io::Result<bool> {
            Ok(true)
        }
        fn password(&self, _: &str) -> io::Result<String> {
            Ok(self.0.borrow_mut().remove(0).to_owned())
        }
    }

    fn options(password: PasswordSource) -> NewOptions {
        NewOptions {
            url: "https://github.com/octocat/Hello-World".into(),
            name: None,
            password,
            open: false,
        }
    }

    fn guard_passes(engine: FakeEngine) -> FakeEngine {
        engine
            .respond(running("quarantine-hello-world"))
            .respond(exec(0, FIREWALL_OK))
            .respond(exec(1, ""))
            .respond(exec(1, ""))
            .respond(sudo_refuses())
    }

    /// Lookups, clone, start and password, for a fresh `new`.
    fn prepared() -> FakeEngine {
        FakeEngine::new()
            .respond(listed(&[("quarantine-base", "Stopped")]))
            .respond(listed(&[("quarantine-base", "Stopped")]))
            .respond(Response::Unit) // clone
            .respond(Response::Unit) // start
            .respond(exec(0, "")) // password set
    }

    fn execs(engine: &FakeEngine) -> Vec<(Vec<String>, Option<Vec<u8>>)> {
        engine
            .calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::Exec { argv, stdin, .. } => Some((argv, stdin)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn new_guards_before_cloning_and_never_puts_the_password_in_argv() {
        let engine = guard_passes(prepared())
            .respond(exec(0, HOME))
            .respond(exec(0, "")) // git clone
            .respond(exec(0, "")) // record repo
            .respond(exec(1, "")); // no .gitmodules
        let prompt = Passwords(RefCell::new(vec![PASSWORD, PASSWORD]));
        commands::new(&engine, Ui::new(), &prompt, options(PasswordSource::Prompt)).unwrap();
        assert_eq!(engine.remaining(), 0);

        let execs = execs(&engine);
        let (password_argv, password_stdin) = &execs[0];
        assert_eq!(&password_argv[..4], ["sudo", "-n", "sh", "-c"]);
        assert_eq!(
            password_stdin.as_deref(),
            Some(format!("quarantine:{PASSWORD}\n").as_bytes())
        );
        for (argv, _) in &execs {
            assert!(
                argv.iter().all(|a| !a.contains(PASSWORD)),
                "password in argv: {argv:?}"
            );
        }
        let guard = execs
            .iter()
            .position(|(argv, _)| argv.iter().any(|a| a == "/usr/sbin/nft"))
            .unwrap();
        let clone = execs
            .iter()
            .position(|(argv, _)| argv.first().is_some_and(|a| a == "git"))
            .unwrap();
        assert!(
            guard < clone,
            "the isolation guard must run before git clone"
        );
        assert_eq!(
            execs[clone].0,
            [
                "git",
                "-c",
                "protocol.allow=never",
                "-c",
                "protocol.https.allow=always",
                "clone",
                "--",
                "https://github.com/octocat/Hello-World",
                "/home/quarantine.guest/Hello-World",
            ]
        );
    }

    #[test]
    fn a_sandbox_that_fails_the_guard_is_deleted_and_nothing_is_cloned() {
        let engine = prepared()
            .respond(running("quarantine-hello-world"))
            .respond(exec(1, "")) // firewall missing
            .respond(exec(1, ""))
            .respond(exec(1, ""))
            .respond(sudo_refuses())
            .respond(Response::Unit); // delete
        let err = commands::new(
            &engine,
            Ui::new(),
            &Passwords(RefCell::new(vec![])),
            options(PasswordSource::Given(PASSWORD.into())),
        )
        .unwrap_err();
        assert!(matches!(err, Error::Policy(_)), "{err:?}");
        assert_eq!(
            engine.calls().last(),
            Some(&Call::Delete(iname("quarantine-hello-world")))
        );
        assert!(
            execs(&engine)
                .iter()
                .all(|(argv, _)| argv.first().is_none_or(|a| a != "git"))
        );
    }

    #[test]
    fn a_failed_password_setup_deletes_the_sandbox() {
        let engine = FakeEngine::new()
            .respond(listed(&[("quarantine-base", "Stopped")]))
            .respond(listed(&[("quarantine-base", "Stopped")]))
            .respond(Response::Unit)
            .respond(Response::Unit)
            .respond(exec(1, ""))
            .respond(Response::Unit); // delete
        let err = commands::new(
            &engine,
            Ui::new(),
            &Passwords(RefCell::new(vec![])),
            options(PasswordSource::Given(PASSWORD.into())),
        )
        .unwrap_err();
        assert!(
            err.to_string()
                .contains("could not set the sandbox password"),
            "{err}"
        );
        assert_eq!(
            engine.calls().last(),
            Some(&Call::Delete(iname("quarantine-hello-world")))
        );
    }

    #[test]
    fn password_rules_are_checked_before_anything_is_created() {
        for (source, text) in [
            (PasswordSource::Given("short".into()), "8 to 1024"),
            (
                PasswordSource::Given("line\nbreak-pass".into()),
                "line breaks",
            ),
            (PasswordSource::Prompt, "do not match"),
        ] {
            let engine = FakeEngine::new()
                .respond(listed(&[("quarantine-base", "Stopped")]))
                .respond(listed(&[("quarantine-base", "Stopped")]));
            let prompt = Passwords(RefCell::new(vec!["first-pass", "other-pass"]));
            let err = commands::new(&engine, Ui::new(), &prompt, options(source)).unwrap_err();
            assert!(err.to_string().contains(text), "{err}");
            assert_eq!(engine.calls().len(), 2, "only the lookups ran");
        }
    }

    #[test]
    fn new_needs_the_base_and_never_overwrites_a_sandbox() {
        let engine = FakeEngine::new().respond(listed(&[]));
        let err = commands::new(
            &engine,
            Ui::new(),
            &Passwords(RefCell::new(vec![])),
            options(PasswordSource::Given(PASSWORD.into())),
        )
        .unwrap_err();
        assert!(
            matches!(err, Error::NoBase) && err.to_string().contains("quarantine init"),
            "{err}"
        );

        let both = &[
            ("quarantine-base", "Stopped"),
            ("quarantine-hello-world", "Stopped"),
        ];
        let engine = FakeEngine::new()
            .respond(listed(both))
            .respond(listed(both));
        let err = commands::new(
            &engine,
            Ui::new(),
            &Passwords(RefCell::new(vec![])),
            options(PasswordSource::Given(PASSWORD.into())),
        )
        .unwrap_err();
        assert!(matches!(err, Error::SandboxExists(_)), "{err:?}");
    }

    #[test]
    fn a_running_base_is_stopped_before_it_is_copied() {
        let engine = FakeEngine::new()
            .respond(listed(&[("quarantine-base", "Running")]))
            .respond(listed(&[("quarantine-base", "Running")]))
            .respond(Response::Unit) // stop base
            .respond(Response::Unit) // clone
            .respond(Response::Unit) // start
            .respond(exec(1, "")) // password fails, ends the test early
            .respond(Response::Unit); // delete
        let _ = commands::new(
            &engine,
            Ui::new(),
            &Passwords(RefCell::new(vec![])),
            options(PasswordSource::Given(PASSWORD.into())),
        );
        assert_eq!(engine.calls()[2], Call::Stop(iname("quarantine-base")));
    }

    #[test]
    fn a_failed_copy_of_the_base_is_cleaned_up() {
        let engine = FakeEngine::new()
            .respond(listed(&[("quarantine-base", "Stopped")]))
            .respond(listed(&[("quarantine-base", "Stopped")]))
            .fail(quarantine::lima::Error::CommandFailed {
                command: "limactl clone".into(),
                code: Some(1),
                stderr: "disk full".into(),
            })
            .respond(Response::Unit); // delete of the partial copy
        let err = commands::new(
            &engine,
            Ui::new(),
            &Passwords(RefCell::new(vec![])),
            options(PasswordSource::Given(PASSWORD.into())),
        )
        .unwrap_err();
        assert!(err.to_string().contains("disk full"), "{err}");
        assert_eq!(
            engine.calls().last(),
            Some(&Call::Delete(iname("quarantine-hello-world")))
        );
    }

    #[test]
    fn an_engine_error_after_the_guard_still_deletes_the_sandbox() {
        let engine = guard_passes(prepared())
            .fail(quarantine::lima::Error::CommandFailed {
                command: "limactl shell".into(),
                code: Some(255),
                stderr: "ssh: connection reset".into(),
            })
            .respond(Response::Unit); // delete
        let err = commands::new(
            &engine,
            Ui::new(),
            &Passwords(RefCell::new(vec![])),
            options(PasswordSource::Given(PASSWORD.into())),
        )
        .unwrap_err();
        assert!(err.to_string().contains("connection reset"), "{err}");
        assert_eq!(
            engine.calls().last(),
            Some(&Call::Delete(iname("quarantine-hello-world")))
        );
    }

    #[test]
    fn open_guards_then_starts_the_shell_in_the_repository() {
        let engine = guard_passes(
            FakeEngine::new().respond(listed(&[("quarantine-hello-world", "Running")])),
        )
        .respond(exec(0, HOME))
        .respond(exec(0, "Hello-World\n"))
        .respond(exec(
            0,
            "quarantine:x:501:1000:quarantine:/home/quarantine.guest:/bin/zsh\n",
        ))
        .respond(Response::Unit); // shell
        commands::open(&engine, Ui::new(), "hello-world").unwrap();
        assert_eq!(
            engine.calls().last(),
            Some(&Call::Shell {
                name: iname("quarantine-hello-world"),
                workdir: "/home/quarantine.guest/Hello-World".into(),
                shell: "/bin/zsh".into(),
            })
        );
    }

    #[test]
    fn open_ignores_a_tampered_repository_record() {
        let engine = guard_passes(
            FakeEngine::new().respond(listed(&[("quarantine-hello-world", "Running")])),
        )
        .respond(exec(0, HOME))
        .respond(exec(0, "../../etc; rm -rf ~\n"))
        .respond(exec(
            0,
            "quarantine:x:501:1000::/home/quarantine.guest:/tmp/evil\n",
        ))
        .respond(Response::Unit);
        commands::open(&engine, Ui::new(), "hello-world").unwrap();
        assert_eq!(
            engine.calls().last(),
            Some(&Call::Shell {
                name: iname("quarantine-hello-world"),
                workdir: HOME.into(),
                shell: "/bin/bash".into(),
            })
        );
    }

    #[test]
    fn open_refuses_a_sandbox_that_lost_its_isolation() {
        let engine = FakeEngine::new()
            .respond(listed(&[("quarantine-hello-world", "Stopped")]))
            .respond(Response::Unit) // start
            .respond(running("quarantine-hello-world"))
            .respond(exec(0, FIREWALL_OK))
            .respond(exec(0, "/Users\n")) // a host folder appeared
            .respond(exec(1, ""))
            .respond(sudo_refuses());
        let err = commands::open(&engine, Ui::new(), "hello-world").unwrap_err();
        assert!(err.to_string().contains("mounted: /Users"), "{err}");
        assert!(
            !engine
                .calls()
                .iter()
                .any(|c| matches!(c, Call::Shell { .. }))
        );
    }
}

mod doctor {
    use super::*;
    use quarantine::config::Config;
    use quarantine::lima::{ExecOutput, Version};
    use quarantine::template;
    use std::path::Path;

    fn with_config(name: &str, status: &str, config: &Config) -> Instance {
        let rendered: serde_json::Value = serde_json::from_str(&template::render(config)).unwrap();
        let line = serde_json::json!({ "name": name, "status": status, "dir": "/tmp/x", "config": rendered });
        parse_list_json(&line.to_string()).unwrap().remove(0)
    }

    fn version() -> Response {
        Response::Version(Version::parse("limactl version 2.3.1").unwrap())
    }

    fn run(engine: &FakeEngine, config: Result<Config, Error>) -> (Result<(), Error>, String) {
        run_only(engine, config, None)
    }

    fn run_only(
        engine: &FakeEngine,
        config: Result<Config, Error>,
        only: Option<&str>,
    ) -> (Result<(), Error>, String) {
        let mut out = Vec::new();
        let result = commands::doctor(
            engine,
            &mut out,
            Path::new("/nonexistent/config.toml"),
            config,
            only,
        );
        (result, String::from_utf8(out).unwrap())
    }

    #[test]
    fn a_healthy_setup_reports_everything_good() {
        let engine = FakeEngine::new()
            .respond(version())
            .respond(Response::List(vec![with_config(
                "quarantine-base",
                "Stopped",
                &Config::default(),
            )]));
        let (result, out) = run(&engine, Ok(Config::default()));
        result.unwrap();
        assert!(out.contains("✓ Lima 2.3.1"), "{out}");
        assert!(out.contains("using the defaults"), "{out}");
        assert!(
            out.contains("✓ The base VM matches the current configuration"),
            "{out}"
        );
        assert!(
            out.contains("✓ base VM is isolated (stopped; configuration checked)"),
            "{out}"
        );
        assert!(out.ends_with("Everything looks good.\n"), "{out}");
    }

    #[test]
    fn a_changed_configuration_is_a_warning_naming_the_keys() {
        let mut built = Config::default();
        built.vm.memory_gib = 8;
        built.tools.docker = false;
        let engine = FakeEngine::new()
            .respond(version())
            .respond(Response::List(vec![with_config(
                "quarantine-base",
                "Stopped",
                &built,
            )]));
        let (result, out) = run(&engine, Ok(Config::default()));
        result.unwrap();
        assert!(out.contains("! The base VM was built with a different configuration (vm.memory_gib, tools.docker)"), "{out}");
        assert!(
            out.contains("quarantine init --rebuild") && out.contains("1 warning(s)"),
            "{out}"
        );
    }

    #[test]
    fn missing_base_is_a_warning() {
        let engine = FakeEngine::new()
            .respond(version())
            .respond(Response::List(vec![]));
        let (result, out) = run(&engine, Ok(Config::default()));
        result.unwrap();
        assert!(out.contains("! There is no base VM yet"), "{out}");
    }

    #[test]
    fn an_invalid_configuration_fails_but_the_rest_still_runs() {
        let engine = FakeEngine::new()
            .respond(version())
            .respond(Response::List(vec![with_config(
                "quarantine-base",
                "Stopped",
                &Config::default(),
            )]));
        let bad = Error::InvalidPassword("stand-in config error".into());
        let (result, out) = run(&engine, Err(bad));
        assert!(matches!(result, Err(Error::Unhealthy(1))), "{result:?}");
        assert!(
            out.contains("✗ invalid sandbox password: stand-in config error"),
            "{out}"
        );
        assert!(out.contains("base VM is isolated"), "{out}");
    }

    #[test]
    fn a_weakened_stopped_sandbox_fails_from_its_configuration() {
        let mut instance = with_config("quarantine-repo", "Stopped", &Config::default());
        instance.config["mounts"] = serde_json::json!([{ "location": "~" }]);
        let engine = FakeEngine::new()
            .respond(version())
            .respond(Response::List(vec![
                with_config("quarantine-base", "Stopped", &Config::default()),
                instance,
            ]));
        let (result, out) = run(&engine, Ok(Config::default()));
        assert!(matches!(result, Err(Error::Unhealthy(1))), "{result:?}");
        assert!(out.contains("✗ sandbox repo is NOT isolated (stopped; configuration checked): no folders shared with the host"), "{out}");
    }

    #[test]
    fn a_running_sandbox_gets_the_guest_checks() {
        let exec = |code: i32, stdout: &str, stderr: &str| {
            Response::Exec(ExecOutput {
                code: Some(code),
                stdout: stdout.into(),
                stderr: stderr.into(),
            })
        };
        let running = with_config("quarantine-repo", "Running", &Config::default());
        let engine = FakeEngine::new()
            .respond(version())
            .respond(Response::List(vec![running.clone()]))
            .respond(Response::List(vec![running])) // policy lookup
            .respond(exec(1, "", "")) // firewall missing
            .respond(exec(1, "", ""))
            .respond(exec(1, "", ""))
            .respond(exec(1, "", "sudo: a password is required"));
        let (result, out) = run(&engine, Ok(Config::default()));
        assert!(matches!(result, Err(Error::Unhealthy(1))), "{result:?}");
        assert!(
            out.contains("sandbox repo is NOT isolated (fully checked): egress firewall loaded"),
            "{out}"
        );
    }

    fn three_vms() -> Response {
        let mut weak = with_config("quarantine-weak", "Stopped", &Config::default());
        weak.config["mounts"] = serde_json::json!([{ "location": "~" }]);
        Response::List(vec![
            with_config("quarantine-base", "Stopped", &Config::default()),
            with_config("quarantine-good", "Stopped", &Config::default()),
            weak,
        ])
    }

    #[test]
    fn one_sandbox_can_be_checked_alone() {
        let engine = FakeEngine::new().respond(version()).respond(three_vms());
        let (result, out) = run_only(&engine, Ok(Config::default()), Some("good"));
        result.unwrap();
        assert!(out.contains("✓ sandbox good is isolated"), "{out}");
        assert!(!out.contains("weak") && !out.contains("base VM"), "{out}");
        assert!(out.contains("✓ Lima 2.3.1"), "engine still checked: {out}");
    }

    #[test]
    fn checking_one_vm_ignores_problems_in_others() {
        let engine = FakeEngine::new().respond(version()).respond(three_vms());
        let (result, _) = run_only(&engine, Ok(Config::default()), Some("good"));
        assert!(result.is_ok());
        let engine = FakeEngine::new().respond(version()).respond(three_vms());
        let (result, out) = run_only(&engine, Ok(Config::default()), Some("weak"));
        assert!(matches!(result, Err(Error::Unhealthy(1))), "{result:?}");
        assert!(out.contains("sandbox weak is NOT isolated"), "{out}");
    }

    #[test]
    fn the_base_can_be_checked_alone_with_its_drift() {
        let engine = FakeEngine::new().respond(version()).respond(three_vms());
        let (result, out) = run_only(&engine, Ok(Config::default()), Some("base"));
        result.unwrap();
        assert!(
            out.contains("The base VM matches the current configuration"),
            "{out}"
        );
        assert!(
            out.contains("✓ base VM is isolated") && !out.contains("sandbox"),
            "{out}"
        );
    }

    #[test]
    fn an_unknown_name_is_not_found() {
        let engine = FakeEngine::new().respond(version()).respond(three_vms());
        let (result, out) = run_only(&engine, Ok(Config::default()), Some("ghost"));
        assert!(
            out.contains("✗ There is no VM named \"ghost\"") && out.contains("1 problem(s)"),
            "{out}"
        );
        assert!(matches!(result, Err(Error::Unhealthy(1))), "{result:?}");
    }

    #[test]
    fn an_unsupported_lima_fails() {
        let engine = FakeEngine::new()
            .respond(Response::Version(
                Version::parse("limactl version 2.2.0").unwrap(),
            ))
            .respond(Response::List(vec![]));
        let (result, out) = run(&engine, Ok(Config::default()));
        assert!(result.is_err());
        assert!(out.contains("✗ Lima 2.2.0 is not supported"), "{out}");
    }
}

mod doctor_unknown {
    use super::*;
    use quarantine::config::Config;
    use quarantine::lima::Version;
    use std::path::Path;

    #[test]
    fn an_unverifiable_running_vm_is_reported_as_unknown_not_weak() {
        let running = instance("quarantine-repo", "Running");
        let engine = FakeEngine::new()
            .respond(Response::Version(
                Version::parse("limactl version 2.3.1").unwrap(),
            ))
            .respond(Response::List(vec![running]))
            .fail(quarantine::lima::Error::CommandFailed {
                command: "limactl list".into(),
                code: Some(1),
                stderr: "transient".into(),
            });
        let mut out = Vec::new();
        let result = commands::doctor(
            &engine,
            &mut out,
            Path::new("/nonexistent"),
            Ok(Config::default()),
            None,
        );
        let out = String::from_utf8(out).unwrap();
        assert!(matches!(result, Err(Error::Unhealthy(1))), "{result:?}");
        assert!(
            out.contains("✗ sandbox repo: could not verify its isolation:")
                && out.contains("transient"),
            "{out}"
        );
        assert!(!out.contains("NOT isolated"), "{out}");
    }
}
