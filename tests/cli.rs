//! Black-box tests for the `quarantine` binary's public CLI surface.

use std::process::Command;

struct Run {
    success: bool,
    stdout: String,
    stderr: String,
}

fn run(args: &[&str]) -> Run {
    let out = Command::new(env!("CARGO_BIN_EXE_quarantine"))
        .args(args)
        .output()
        .expect("failed to spawn quarantine binary");
    Run {
        success: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

#[test]
fn version_exits_zero_and_prints_crate_version() {
    let out = run(&["--version"]);
    assert!(out.success, "stderr: {}", out.stderr);
    assert_eq!(
        out.stdout.trim(),
        format!("quarantine {}", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(out.stderr, "");
}

#[test]
fn help_exits_zero_and_mentions_quarantine() {
    let out = run(&["--help"]);
    assert!(out.success, "stderr: {}", out.stderr);
    assert!(out.stdout.contains("quarantine"), "stdout: {}", out.stdout);
    assert!(
        out.stdout.contains("does not remove every risk"),
        "stdout: {}",
        out.stdout
    );
    assert_eq!(out.stderr, "");
}

#[test]
fn unknown_flag_fails_with_error_on_stderr() {
    let out = run(&["--definitely-not-a-flag"]);
    assert!(!out.success, "unknown flag unexpectedly succeeded");
    assert_ne!(out.stderr.trim(), "");
    assert!(
        out.stderr.contains("--definitely-not-a-flag"),
        "stderr: {}",
        out.stderr
    );
    assert_eq!(out.stdout, "");
}

#[test]
fn password_stdin_without_input_is_rejected_clearly() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_quarantine"))
        .args([
            "new",
            "https://github.com/octocat/Hello-World",
            "--password-stdin",
            "--no-open",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("stdin is empty"), "{stderr}");
}

#[test]
fn qtine_is_the_same_program_under_a_short_name() {
    let help = std::process::Command::new(env!("CARGO_BIN_EXE_qtine"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(text.contains("Usage: qtine <COMMAND>"), "{text}");
    assert!(text.contains("doctor") && text.contains("new"), "{text}");
    let version = std::process::Command::new(env!("CARGO_BIN_EXE_qtine"))
        .arg("--version")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&version.stdout).trim(),
        format!("quarantine {}", env!("CARGO_PKG_VERSION"))
    );
}
