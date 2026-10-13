// Privacy tests: verify no telemetry, no plaintext transport, no secrets in logs.

use std::fs;
use std::path::Path;

/// Normalize a relative path to forward slashes so the exclusion filters
/// (which match substrings like `node_modules/` and `tests/`) work on
/// Windows too, where `to_string_lossy()` yields backslashes. Without this
/// the filters silently fail on Windows and the scan reads vendored trees —
/// including the scanner's own `tests/` source, producing false positives.
fn normalized_rel(rel: &Path) -> String {
    rel.to_string_lossy().replace('\\', "/")
}

/// Scan source code for telemetry/phone-home patterns in production code.
fn scan_for_telemetry(root: &Path) -> Vec<String> {
    let mut findings = Vec::new();
    let patterns = [
        "analytics(",
        "telemetry(",
        "track_event(",
        "phone_home(",
        "beacon(",
        "mixpanel.",
        "segment.",
        "amplitude.",
        "google.analytics.",
        "firebase.analytics.",
        "posthog.",
        "plausible.",
        "umami.",
    ];

    for entry in walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
    {
        let path = entry.path();
        let rel = path.strip_prefix(root).unwrap_or(path);
        let rel_str = normalized_rel(rel);
        if rel_str.contains("target/")
            || rel_str.contains("node_modules/")
            || rel_str.contains(".git/")
            || rel_str.contains("build/")
            || rel_str.contains("dist/")
            || rel_str.contains("tests/")
        {
            continue;
        }
        // Only scan Rust, TypeScript, Kotlin, Swift source
        if !rel_str.ends_with(".rs")
            && !rel_str.ends_with(".ts")
            && !rel_str.ends_with(".tsx")
            && !rel_str.ends_with(".kt")
            && !rel_str.ends_with(".swift")
        {
            continue;
        }

        if let Ok(content) = fs::read_to_string(path) {
            for (i, line) in content.lines().enumerate() {
                let trimmed = line.trim();
                // Skip comments and documentation
                if trimmed.starts_with("//")
                    || trimmed.starts_with('#')
                    || trimmed.starts_with("*")
                    || trimmed.starts_with("///")
                {
                    continue;
                }
                for pattern in &patterns {
                    if trimmed.contains(pattern) {
                        findings.push(format!("{}:{}: {}", rel_str, i + 1, trimmed.trim()));
                    }
                }
            }
        }
    }
    findings
}

/// Scan source code for hardcoded secrets/credentials.
fn scan_for_hardcoded_secrets(root: &Path) -> Vec<String> {
    let mut findings = Vec::new();
    let patterns = [
        "password = \"",
        "api_key = \"",
        "secret_key = \"",
        "access_key = \"",
        "BEGIN RSA PRIVATE KEY",
        "BEGIN EC PRIVATE KEY",
        "BEGIN PRIVATE KEY",
    ];

    for entry in walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
    {
        let path = entry.path();
        let rel = path.strip_prefix(root).unwrap_or(path);
        let rel_str = normalized_rel(rel);
        if rel_str.contains("target/")
            || rel_str.contains("node_modules/")
            || rel_str.contains(".git/")
            || rel_str.contains("build/")
            || rel_str.contains("dist/")
            || rel_str.contains("test")
        {
            continue;
        }

        if let Ok(content) = fs::read_to_string(path) {
            for pattern in &patterns {
                if content.contains(pattern) {
                    findings.push(format!("{}: contains '{}'", rel_str, pattern));
                }
            }
        }
    }
    findings
}

/// Verify no plaintext transport in production code.
fn verify_no_plaintext_transport(root: &Path) -> Vec<String> {
    let mut findings = Vec::new();
    let patterns = [
        "send_raw(",
        "write_all(&plaintext",
        "std::net::TcpStream::connect(",
        // F2 gap: the raw adb frame reader and the legacy unserved endpoint
        // that carried the CLI plaintext path (stream.rs).
        "RawAdbStream::connect(",
        "localabstract:openmirror",
    ];

    for entry in walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
    {
        let path = entry.path();
        let rel = path.strip_prefix(root).unwrap_or(path);
        let rel_str = normalized_rel(rel);
        if rel_str.contains("target/")
            || rel_str.contains("node_modules/")
            || rel_str.contains(".git/")
            || rel_str.contains("tests/")
        {
            continue;
        }
        if !rel_str.ends_with(".rs") && !rel_str.ends_with(".kt") && !rel_str.ends_with(".swift") {
            continue;
        }

        if let Ok(content) = fs::read_to_string(path) {
            for (i, line) in content.lines().enumerate() {
                let trimmed = line.trim();
                if trimmed.starts_with("//") {
                    continue;
                }
                for pattern in &patterns {
                    if trimmed.contains(pattern) {
                        findings.push(format!("{}:{}: {}", rel_str, i + 1, trimmed));
                    }
                }
            }
        }
    }
    findings
}

/// Verify no secrets logged in production code.
fn scan_for_log_secrets(root: &Path) -> Vec<String> {
    let mut findings = Vec::new();
    let secret_patterns = [
        "session_key",
        "shared_secret",
        "private_key",
        "encryption_key",
    ];

    for entry in walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
    {
        let path = entry.path();
        let rel = path.strip_prefix(root).unwrap_or(path);
        let rel_str = normalized_rel(rel);
        if rel_str.contains("target/")
            || rel_str.contains("node_modules/")
            || rel_str.contains(".git/")
            || rel_str.contains("test")
        {
            continue;
        }

        if let Ok(content) = fs::read_to_string(path) {
            for (i, line) in content.lines().enumerate() {
                if line.contains("tracing::")
                    || line.contains("log::")
                    || line.contains("println!")
                    || line.contains("eprintln!")
                {
                    for pattern in &secret_patterns {
                        if line.to_lowercase().contains(pattern) {
                            findings.push(format!(
                                "{}:{}: logs secret '{}'",
                                rel_str,
                                i + 1,
                                pattern
                            ));
                        }
                    }
                }
            }
        }
    }
    findings
}

#[test]
fn no_telemetry_in_codebase() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let findings = scan_for_telemetry(root);
    if !findings.is_empty() {
        panic!("Telemetry calls found:\n{}", findings.join("\n"));
    }
}

#[test]
fn no_hardcoded_secrets() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let findings = scan_for_hardcoded_secrets(root);
    if !findings.is_empty() {
        panic!("Hardcoded secrets found:\n{}", findings.join("\n"));
    }
}

#[test]
fn no_plaintext_transport() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let findings = verify_no_plaintext_transport(root);
    if !findings.is_empty() {
        panic!("Plaintext transport found:\n{}", findings.join("\n"));
    }
}

#[test]
fn no_log_secrets_in_production_code() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let findings = scan_for_log_secrets(root);
    if !findings.is_empty() {
        panic!("Secrets in logs:\n{}", findings.join("\n"));
    }
}

#[test]
fn e2e_encryption_enforced() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/transport");
    let common = fs::read_to_string(root.join("common.rs")).unwrap();
    let quic = fs::read_to_string(root.join("quic.rs")).unwrap();

    assert!(common.contains("encrypt("), "Transport common must encrypt");
    assert!(common.contains("decrypt("), "Transport common must decrypt");
    assert!(
        quic.contains("decrypt_video_frame"),
        "QUIC must use decrypt_video_frame"
    );
    assert!(
        common.contains("send_control_frame"),
        "Transport common must send encrypted control frames"
    );
}

/// Council F2: the CLI's stream command carries the video session path —
/// it must go through the E2E handshake + decryption, never the raw reader.
#[test]
fn cli_uses_encrypted_transport() {
    let cli_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("cli/src");
    let name = "stream.rs";
    let content = fs::read_to_string(cli_root.join(name))
        .unwrap_or_else(|e| panic!("failed to read {name}: {e}"));
    assert!(
        content.contains("encrypted_stream"),
        "crates/cli/src/{name} must use the E2E encrypted transport (council F2)"
    );
    assert!(
        !content.contains("RawAdbStream"),
        "crates/cli/src/{name} must not use the raw plaintext transport (council F2)"
    );
    assert!(
        !content.contains("localabstract:openmirror"),
        "crates/cli/src/{name} must not target the legacy plaintext endpoint (council F2)"
    );
}
