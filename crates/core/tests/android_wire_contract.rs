// Wire contract: the Android server APK must stay byte-aligned with the Rust
// wire protocol (bincode video frame layout, ct-only control ciphertext_len,
// epoch-aware nonce, ControlEvent variant table, G1 session-info frame 0x05).

use std::fs;
use std::path::Path;

#[test]
fn android_wire_format_matches_rust_contract() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent() // crates/
        .and_then(|p| p.parent()) // repo root
        .unwrap();
    let server = fs::read_to_string(
        root.join("android-server/server-apk/src/main/java/com/openmirror/server/SocketServer.kt"),
    )
    .expect("read server-apk SocketServer.kt");

    // Rust sends ControlEvent variants 0..=4 (Touch, Key, Scroll, Rotate,
    // Rekey — Rekey = 4). The stale arm at 5 silently dropped every rekey.
    assert!(
        server.contains("4 -> { // Rekey"),
        "server-apk: missing Rekey arm at variant 4"
    );
    assert!(
        !server.contains("5 -> { // Rekey"),
        "server-apk: stale Rekey arm at variant 5 (Rust sends Rekey = 4)"
    );
    assert!(
        server.contains("fun parseControlWire"),
        "server-apk: control frame parse not extracted"
    );

    // USB: Rust writes ciphertext_len as ct-only (tag follows on the wire).
    assert!(
        !server.contains("cipherLen - 16"),
        "server-apk: tag-inclusive ciphertext_len (Rust build_control_frame writes ct-only)"
    );
    assert!(
        server.contains("fun buildWireNonce"),
        "server-apk: nonce builder missing"
    );
    assert!(
        server.contains("if (epoch == 0)"),
        "server-apk: epoch-0 nonce branch missing (Rust uses [8B seq][4B stream] at epoch 0)"
    );

    // Bincode video framing: serde enum discriminants are u32 = declaration
    // index (FrameType::VideoFrame / FramePayload::Video are both first → 0),
    // and Vec<u8> length is u64.
    assert!(
        server.contains("FRAME_TYPE_VIDEO: Int = 0"),
        "server-apk: frame_type must be bincode u32 variant 0"
    );
    assert!(
        server.contains("FRAME_PAYLOAD_VIDEO_VARIANT: Int = 0"),
        "server-apk: payload variant must be bincode u32 variant 0"
    );
    assert!(
        server.contains("putLong(ciphertext.size"),
        "server-apk: bincode Vec length must be u64"
    );

    // G1 session-info: desktop display name frame (frame_type 0x05), same
    // envelope/key as control, surfaced only post-TOFU-trust on device.
    let enc_stream = fs::read_to_string(root.join("crates/core/src/transport/encrypted_stream.rs"))
        .expect("read encrypted_stream.rs");
    assert!(
        enc_stream.contains("send_session_info().await"),
        "desktop: session-info not sent on the USB transport"
    );

    assert!(
        server.contains("FRAME_TYPE_SESSION_INFO: Int = 0x05"),
        "server-apk: SESSION_INFO frame type must be 0x05 (Rust SESSION_INFO_FRAME_TYPE)"
    );
    assert!(
        server.contains("parseControlWire(frameData, FRAME_TYPE_SESSION_INFO)"),
        "server-apk: session-info must parse through the shared envelope parser with type 0x05"
    );
    assert!(
        server.contains("pendingSessionName"),
        "server-apk: pre-trust session-info must be deferred, not displayed"
    );
    assert!(
        server.contains("pendingSessionName?.let"),
        "server-apk: deferred name must be flushed on trust confirmation"
    );
    assert!(
        server.contains("fun parseSessionInfoName"),
        "server-apk: session-info payload must be validated as a displayable name"
    );
}

/// Canonical vectors have synced copies (Rust source of truth + APK test
/// resources) — only `cargo test` runs in CI, so a stale copy must fail HERE
/// instead of drifting silently. Byte-for-byte equality, not semantic.
#[test]
fn crypto_vector_copies_stay_byte_identical() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent() // crates/
        .and_then(|p| p.parent()) // repo root
        .unwrap();
    let copies = [
        "crates/core/tests/crypto-vectors.json",
        "android-server/server-apk/src/test/resources/crypto-vectors.json",
    ];
    let canonical = fs::read(root.join(copies[0])).expect("read canonical crypto-vectors.json");
    for path in &copies[1..] {
        let bytes = fs::read(root.join(path)).unwrap_or_else(|e| panic!("read {path}: {e}"));
        assert_eq!(
            canonical, bytes,
            "{path} is stale — re-sync it from crates/core/tests/crypto-vectors.json"
        );
    }
}
