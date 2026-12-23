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
