//! Integration tests for `quarantine::lima` through its public API.
//!
//! The real [`Limactl`] engine is pointed at tiny shell scripts in a scratch directory, so
//! these tests never touch real VMs. The `#[ignore]` test reads the real `limactl list`.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use quarantine::lima::{Error, InstanceName, InstanceStatus, Limactl, Version, VmEngine};

/// Scratch directory under the system temp dir, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "quarantine-lima-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).expect("create scratch dir");
        Self(dir)
    }

    /// Writes an executable `/bin/sh` script and returns an engine that uses it as `limactl`.
    fn engine(&self, body: &str) -> Limactl {
        let path = self.0.join("limactl");
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("chmod script");
        Limactl::with_binary(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn name(s: &str) -> InstanceName {
    InstanceName::new(s).unwrap()
}

#[test]
fn missing_binary_is_not_installed() {
    let scratch = Scratch::new();
    let missing = scratch.path().join("does-not-exist");
    let engine = Limactl::with_binary(&missing);
    match engine.version() {
        Err(Error::NotInstalled { binary }) => assert_eq!(binary, missing),
        other => panic!("expected NotInstalled, got {other:?}"),
    }
    assert!(matches!(engine.list(), Err(Error::NotInstalled { .. })));
}

#[test]
fn failing_command_maps_exit_code_and_trimmed_stderr() {
    let scratch = Scratch::new();
    let engine = scratch.engine("echo '  boom: instance broken  ' >&2\nexit 1");
    match engine.list() {
        Err(Error::CommandFailed {
            command,
            code,
            stderr,
        }) => {
            assert!(
                command.ends_with("limactl --tty=false list --json"),
                "{command}"
            );
            assert_eq!(code, Some(1));
            assert_eq!(stderr, "boom: instance broken");
        }
        other => panic!("expected CommandFailed, got {other:?}"),
    }
    let err = engine.start(&name("demo")).unwrap_err();
    assert!(
        err.to_string()
            .contains("failed (exit code 1): boom: instance broken"),
        "{err}"
    );
}

#[test]
fn list_parses_real_sanitized_output() {
    let scratch = Scratch::new();
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/limactl-list-stopped.ndjson"
    );
    let engine = scratch.engine(&format!("cat '{fixture}'"));
    let list = engine.list().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "sbx-base");
    assert_eq!(list[0].status, InstanceStatus::Stopped);
    assert_eq!(engine.instance(&name("sbx-base")).unwrap().cpus, 4);
    assert!(matches!(
        engine.instance(&name("nope")),
        Err(Error::InstanceNotFound(n)) if n.as_str() == "nope"
    ));
}

#[test]
fn malformed_list_output_is_invalid_json() {
    let scratch = Scratch::new();
    let engine = scratch.engine("echo 'level=fatal msg=oops'");
    assert!(matches!(engine.list(), Err(Error::InvalidJson { .. })));
}

#[test]
fn version_is_parsed_and_minimum_enforced() {
    let scratch = Scratch::new();
    let old = scratch.engine("echo 'limactl version 2.2.4'");
    assert_eq!(old.version().unwrap(), Version::parse("2.2.4").unwrap());
    assert!(matches!(
        old.supported_version(),
        Err(Error::UnsupportedVersion { .. })
    ));

    let ok = scratch.engine("echo 'limactl version 2.3.0'");
    assert_eq!(ok.supported_version().unwrap().to_string(), "2.3.0");

    let garbage = scratch.engine("echo 'something else'");
    assert!(matches!(
        garbage.version(),
        Err(Error::InvalidVersion { .. })
    ));
}

#[test]
fn arguments_are_passed_separately_without_a_shell() {
    let scratch = Scratch::new();
    let engine = scratch.engine("for a in \"$@\"; do printf '%s\\n' \"$a\"; done");
    let out = engine
        .exec(
            &name("demo"),
            &["echo", "two words", "$HOME", ";rm -rf /"],
            None,
        )
        .unwrap();
    assert!(out.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "--tty=false\nshell\n--workdir=/\n--\ndemo\necho\ntwo words\n$HOME\n;rm -rf /\n"
    );
}

#[test]
fn exec_closes_stdin_unless_bytes_are_given() {
    let scratch = Scratch::new();
    // `cat` would block forever if stdin were inherited from an interactive caller.
    let engine = scratch.engine("cat");
    let closed = engine.exec(&name("demo"), &["true"], None).unwrap();
    assert_eq!(closed.stdout, b"");
    let fed = engine
        .exec(&name("demo"), &["true"], Some(b"hello\n"))
        .unwrap();
    assert_eq!(fed.stdout, b"hello\n");
}

#[test]
fn exec_reports_guest_failure_as_output_not_error() {
    let scratch = Scratch::new();
    let engine = scratch.engine("echo out; echo err >&2; exit 7");
    let out = engine.exec(&name("demo"), &["false"], None).unwrap();
    assert_eq!(out.code, Some(7));
    assert!(!out.success());
    assert_eq!(out.stdout, b"out\n");
    assert_eq!(out.stderr, b"err\n");
    assert!(matches!(
        engine.exec(&name("demo"), &[], None),
        Err(Error::EmptyCommand)
    ));
}

#[test]
fn create_feeds_template_on_stdin() {
    let scratch = Scratch::new();
    let log = scratch.path().join("log");
    let engine = scratch.engine(&format!(
        "printf '%s|' \"$@\" > '{}'; cat >> '{}'",
        log.display(),
        log.display()
    ));
    engine.create(&name("demo"), "cpus: 2\n").unwrap();
    assert_eq!(
        fs::read_to_string(&log).unwrap(),
        "--tty=false|create|--name=demo|-|cpus: 2\n"
    );
}

#[test]
fn lifecycle_commands_use_expected_arguments() {
    let scratch = Scratch::new();
    let log = scratch.path().join("log");
    let engine = scratch.engine(&format!(
        "printf '%s|' \"$@\" >> '{}'; echo >> '{}'",
        log.display(),
        log.display()
    ));
    engine.start(&name("a")).unwrap();
    engine.stop(&name("a")).unwrap();
    engine.clone_instance(&name("a"), &name("b")).unwrap();
    engine.delete(&name("b")).unwrap();
    engine
        .copy_to(&name("b"), Path::new("/tmp/src dir"), "/home/x")
        .unwrap();
    assert_eq!(
        fs::read_to_string(&log).unwrap(),
        "--tty=false|start|a|\n\
         --tty=false|stop|a|\n\
         --tty=false|clone|a|b|\n\
         --tty=false|delete|--force|b|\n\
         --tty=false|copy|--recursive|--|/tmp/src dir|b:/home/x|\n"
    );
}

#[test]
fn copy_rejects_ambiguous_paths() {
    let engine = Limactl::with_binary("/nonexistent/limactl");
    for (host, guest) in [("/tmp/a:b", "/x"), ("", "/x"), ("/tmp/a", "relative")] {
        assert!(
            matches!(
                engine.copy_to(&name("demo"), Path::new(host), guest),
                Err(Error::InvalidCopyPath { .. })
            ),
            "{host:?} -> {guest:?}"
        );
    }
}

#[test]
fn validate_passes_template_file_and_cleans_up() {
    let scratch = Scratch::new();
    let seen = scratch.path().join("seen");
    // Record the path and contents the engine received; fail to check stderr mapping too.
    let engine = scratch.engine(&format!(
        "f=\"$4\"; printf '%s' \"$f\" > '{seen}'; cat \"$f\" >> '{seen}.body'; \
         echo 'invalid template' >&2; exit 1",
        seen = seen.display()
    ));
    match engine.validate("cpus: \"abc\"\n") {
        Err(Error::CommandFailed { stderr, .. }) => assert_eq!(stderr, "invalid template"),
        other => panic!("expected CommandFailed, got {other:?}"),
    }
    let used = fs::read_to_string(&seen).unwrap();
    assert_eq!(
        Path::new(&used).extension().and_then(|e| e.to_str()),
        Some("yaml")
    );
    assert_eq!(
        fs::read_to_string(format!("{}.body", seen.display())).unwrap(),
        "cpus: \"abc\"\n"
    );
    assert!(
        !Path::new(&used).exists(),
        "temporary template was not removed"
    );
}

#[test]
fn invalid_names_convert_into_engine_errors() {
    let err: Error = InstanceName::new("Bad Name").unwrap_err().into();
    assert!(matches!(err, Error::InvalidName(_)));
}

/// Reads the real `limactl list --json` (read-only). Run with `cargo test -- --ignored`.
#[test]
#[ignore = "requires a local Lima installation"]
fn real_limactl_list_is_parsed() {
    let engine = Limactl::new();
    let version = engine.supported_version().unwrap();
    assert!(version >= quarantine::lima::MINIMUM_VERSION);
    for instance in engine.list().unwrap() {
        assert_ne!(instance.name, "");
        assert!(instance.dir.is_absolute(), "{:?}", instance.dir);
    }
}
