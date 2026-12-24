// End-to-end checks for the compiled binary: exit codes, JSON shapes and
// no-session behavior (no device or keychain required).

use std::process::Command;

use serde_json::Value;

fn run(args: &[&str], state_dir: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_openmirror"))
        .args(args)
        .env("OPENMIRROR_CLI_STATE_DIR", state_dir)
        .output()
        .expect("run openmirror")
}

fn json_stdout(output: &std::process::Output) -> Value {
    serde_json::from_slice(&output.stdout).expect("stdout is JSON")
}

#[test]
fn status_without_session_is_json_and_zero() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(&["status", "--json"], dir.path());
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        json_stdout(&out),
        serde_json::json!({
            "ok": true,
            "connected": false,
            "serial": null,
            "transport": null,
            "port": null,
            "sas": null,
            "sas_verified": false,
        })
    );
}

#[test]
fn disconnect_without_session_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(&["disconnect", "--json"], dir.path());
    assert!(out.status.success());
    assert_eq!(json_stdout(&out)["connected"], Value::from(false));
}

#[test]
fn input_without_session_errors_with_stable_json_and_exit_one() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(&["input", "tap", "10", "20", "--json"], dir.path());
    assert_eq!(out.status.code(), Some(1));
    let value = json_stdout(&out);
    assert_eq!(value["ok"], Value::from(false));
    assert_eq!(value["error"]["code"], Value::from("not_connected"));
    assert!(value["error"]["message"].is_string());
}

#[test]
fn diagnose_without_session_is_redacted_json_and_zero() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(&["diagnose", "--json"], dir.path());
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value = json_stdout(&out);
    assert_eq!(value["ok"], Value::from(true));
    assert_eq!(value["version"], Value::from(1));
    assert_eq!(
        value["session"],
        serde_json::json!({
            "connected": false,
            "transport": null,
            "port": null,
            "route": null,
            "key_epoch": null,
            "sas_verified": null,
            "rtt_ms": null,
            "abr_bitrate_kbps": null,
            "last_error": null,
        })
    );
    let checks = value["checks"].as_array().expect("checks array");
    for id in [
        "adb",
        "keychain",
        "mdns",
        "lan_reachability",
        "listening_port",
        "firewall",
        "trust_pin",
    ] {
        assert!(
            checks.iter().any(|check| check["id"] == id),
            "missing diagnostic check {id}"
        );
    }
    for check in checks {
        assert!(check["status"].is_string());
        assert!(check["summary"].is_string());
        assert!(check.get("id").is_some());
        assert!(!check.to_string().contains("/home/"));
        assert!(!check.to_string().contains("/root/"));
    }
}

#[test]
fn usage_errors_exit_two_and_use_json_when_requested() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(&["--json", "frobnicate"], dir.path());
    assert_eq!(out.status.code(), Some(2));
    let value = json_stdout(&out);
    assert_eq!(value["ok"], Value::from(false));
    assert_eq!(value["error"]["code"], Value::from("usage"));

    let out = run(&["trust", "--json"], dir.path());
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(json_stdout(&out)["error"]["code"], Value::from("usage"));
}

#[test]
fn human_help_version_and_completions_work() {
    let dir = tempfile::tempdir().unwrap();
    let help = run(&["help"], dir.path());
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("COMMANDS:"));

    let version = run(&["version", "--json"], dir.path());
    assert!(version.status.success());
    assert_eq!(json_stdout(&version)["ok"], Value::from(true));

    let completions = run(&["completions", "bash"], dir.path());
    assert!(completions.status.success());
    assert!(
        String::from_utf8_lossy(&completions.stdout).contains("complete -F _openmirror openmirror")
    );
}
