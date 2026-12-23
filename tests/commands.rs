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
        commands::init(&engine, Ui::new(), &Config::default(), false).unwrap();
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
    fn an_existing_base_is_kept_without_rebuild() {
        let engine = FakeEngine::new()
            .respond(version())
            .respond(listed(&[("quarantine-base", "Stopped")]));
        let err = commands::init(&engine, Ui::new(), &Config::default(), false).unwrap_err();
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
        commands::init(&engine, Ui::new(), &Config::default(), true).unwrap();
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
        let err = commands::init(&engine, Ui::new(), &Config::default(), true).unwrap_err();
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
        let err = commands::init(&engine, Ui::new(), &Config::default(), false).unwrap_err();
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
        let err = commands::init(&engine, Ui::new(), &Config::default(), false).unwrap_err();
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
        let err = commands::init(&engine, Ui::new(), &Config::default(), false).unwrap_err();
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
        let err = commands::init(&engine, Ui::new(), &Config::default(), false).unwrap_err();
        assert!(err.to_string().contains("2.3.0"), "{err}");
        assert_eq!(engine.calls().len(), 1);
    }
}
