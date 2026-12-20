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

/// Loopback injector port and 32-byte token length are pinned on both sides
/// of the wire: Rust launches the helper and generates the token, Kotlin
/// validates it. Drift on either side silently breaks shell-UID injection.
// shortcut: pins constants by matching source-string literals, upgrade to generated constants if either side gains codegen.
#[test]
fn injector_port_and_token_length_match_cross_language() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent() // crates/
        .and_then(|p| p.parent()) // repo root
        .unwrap();
    let protocol =
        fs::read_to_string(root.join(
            "android-server/server-apk/src/main/java/com/openmirror/server/InjectorProtocol.kt",
        ))
        .expect("read InjectorProtocol.kt");
    assert!(
        protocol.contains("internal const val INJECTOR_TOKEN_LEN = 32"),
        "InjectorProtocol.kt: INJECTOR_TOKEN_LEN must be 32 (Rust INJECTOR_TOKEN_BYTES)"
    );

    let adb =
        fs::read_to_string(root.join("crates/core/src/transport/adb.rs")).expect("read adb.rs");
    assert!(
        adb.contains("const INJECTOR_TOKEN_BYTES: usize = 32;"),
        "adb.rs: INJECTOR_TOKEN_BYTES must be 32 (Kotlin INJECTOR_TOKEN_LEN)"
    );
    assert!(
        adb.contains("const INJECTOR_PORT: u16 = 7101;"),
        "adb.rs: INJECTOR_PORT must be 7101"
    );
}

/// Stock Android `INJECT_EVENTS` is signature-level, so the app must not call
/// `InputInjector` directly: dispatch goes through the token-authenticated
/// shell-UID helper (behind the same `controlAuthorized` trust gate).
#[test]
fn stock_injection_uses_shell_uid_helper_with_token_gate() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap();
    let read = |p: &str| fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
    let server =
        read("android-server/server-apk/src/main/java/com/openmirror/server/SocketServer.kt");
    let main =
        read("android-server/server-apk/src/main/java/com/openmirror/server/InjectorMain.kt");
    let bridge =
        read("android-server/server-apk/src/main/java/com/openmirror/server/InjectorBridge.kt");
    let service =
        read("android-server/server-apk/src/main/java/com/openmirror/server/MirrorService.kt");
    let injector =
        read("android-server/server-apk/src/main/java/com/openmirror/server/InputInjector.kt");
    // 9-arg KeyEvent ctor takes deviceId at position 7 and defaults source=0;
    // SOURCE_KEYBOARD must be the 10th arg (after flags), not deviceId.
    let key_fn = injector
        .split("fun injectKey(")
        .nth(1)
        .and_then(|s| s.split("fun injectScroll(").next())
        .unwrap_or("");
    assert!(
        key_fn
            .find("InputDevice.SOURCE_KEYBOARD")
            .zip(key_fn.find("// flags"))
            .is_some_and(|(source, flags)| source > flags),
        "injectKey must pass SOURCE_KEYBOARD as the KeyEvent source (last arg)"
    );
    let adb = read("crates/core/src/transport/adb.rs");

    assert!(
        !server.contains("InputInjector."),
        "app process cannot inject on stock devices; only the shell-UID helper may call InputInjector"
    );
    let gate = server
        .find("if (!controlAuthorized)")
        .expect("SocketServer: missing controlAuthorized gate");
    let send = server
        .find("InjectorBridge.send(command)")
        .expect("SocketServer: missing optional injector forward");
    assert!(
        gate < send,
        "controlAuthorized gate must precede shell-injector dispatch"
    );

    let auth = main
        .find("isInjectorTokenValid(token, provided)")
        .expect("InjectorMain: missing token authentication");
    let touch = main
        .find("InputInjector.injectTouch(")
        .expect("InjectorMain: missing touch injection");
    assert!(auth < touch, "helper must authenticate before injecting");
    assert!(
        main.contains("InetAddress.getByName(\"127.0.0.1\")"),
        "helper must bind loopback only"
    );

    assert!(
        bridge.contains("out.write(t)") && bridge.contains("if (ack != AUTH_ACK)"),
        "app bridge must present the per-deploy token and require helper ACK"
    );
    assert!(
        service.contains("InjectorBridge.configure("),
        "MirrorService must configure the injector bridge from launch extras"
    );

    assert!(
        adb.contains("com.openmirror.server.InjectorMain {INJECTOR_PORT} {token}"),
        "deploy must launch the shell-UID InjectorMain helper"
    );
    assert!(
        adb.contains("\"injector_token\"") && adb.contains("safe_combined"),
        "deploy must pass the token to the app and redact it from launch output"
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
