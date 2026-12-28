// P0-4: the privacy policy, security model, and README must describe the
// shipped trust defaults (loopback USB, opt-in LAN, persistent Android
// identity, no media before consent, no silent session takeover) and must not
// regress to stale claims.

use std::fs;
use std::path::Path;

fn repo_file(rel: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap();
    fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

fn assert_has(doc: &str, name: &str, needle: &str) {
    assert!(doc.contains(needle), "{name}: missing {needle:?}");
}

fn assert_absent(doc: &str, name: &str, needle: &str) {
    assert!(!doc.contains(needle), "{name}: stale claim {needle:?}");
}

#[test]
fn docs_match_p0_trust_behavior() {
    let readme = repo_file("README.md");
    for needle in [
        "USB is the\ndefault transport",
        "opt-in",
        "Loopback-only Android USB socket",
        "AndroidKeyStore",
        "video and audio are withheld on both sides until trust is authorized",
        "new\nLAN connection cannot silently replace an active session",
    ] {
        assert_has(&readme, "README.md", needle);
    }
    assert_absent(&readme, "README.md", "Mirroring\nitself is still USB-only");
    assert_absent(&readme, "README.md", "still USB-only");

    let security = repo_file("docs/security-model.md");
    for needle in [
        "InetAddress.getLoopbackAddress()",
        "explicit `enable_lan` extra or pairing URI",
        "stable device identity ciphertext",
        "wrapped by a non-exportable AndroidKeyStore AES-256-GCM key",
        "withholds USB video/audio and control",
        "Desktop withholds USB video/audio",
        "A second connection is closed and its streams aborted",
        "RotationRequired",
    ] {
        assert_has(&security, "docs/security-model.md", needle);
    }
    for stale in [
        "device has no persistent identity private key",
        "ephemeral per handshake",
        "ephemeral handshake key",
        "no persistent device identity key",
        "discovery_seed` / `openmirror_identity",
    ] {
        assert_absent(&security, "docs/security-model.md", stale);
    }

    let privacy = repo_file("docs/Privacy_Policy.md");
    for needle in [
        "over your local network when you explicitly opt in",
        "`openmirror_identity`",
        "`openmirror_trusted`",
        "`session_history`",
        "`allowBackup=false`",
        "AndroidKeyStore AES-256-GCM key",
        "Video and audio are withheld on both sides until trust is",
        "session history is retained",
        "No log files are written to disk",
    ] {
        assert_has(&privacy, "docs/Privacy_Policy.md", needle);
    }
    assert_absent(&privacy, "docs/Privacy_Policy.md", "USB-only");
    assert_absent(&privacy, "docs/Privacy_Policy.md", "only `app_settings`");

    let docs_readme = repo_file("docs/README.md");
    assert_absent(
        &docs_readme,
        "docs/README.md",
        "pinned to the in-app copy by a parity test",
    );
}
