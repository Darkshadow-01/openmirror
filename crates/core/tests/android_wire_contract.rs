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

/// Phase 2a: append-only message codecs and the Kotlin Clipboard arm inside
/// the trust gate must stay byte/cap-aligned with the Rust source of truth.
#[test]
fn phase2a_kotlin_mirror_and_dispatch_match_rust_contract() {
    use openmirror_core::protocol::continuity::SESSION_INFO_FRAME_TYPE;
    use openmirror_core::protocol::continuity::{
        ABR_MAX_BITRATE_KBPS, ABR_MAX_DECODE_P50_US, ABR_MAX_RTT_US, ABR_MIN_BITRATE_KBPS,
        AUDIO_MAX_CHANNELS, AUDIO_OPUS_FRAME_DURATION_MS, AUDIO_OPUS_MAX_BYTES,
        AUDIO_OPUS_SAMPLE_RATE_HZ, CAPABILITY_DISPLAY_NAME_MAX_BYTES, CAPABILITY_FILE_TRANSFER,
        FILE_CHUNK_DEFAULT_BYTES, FILE_CHUNK_MAX_BYTES, FILE_NAME_MAX_BYTES, FILE_SHA256_LEN,
        FRAME_TYPE_ABR_FEEDBACK, FRAME_TYPE_AUDIO, FRAME_TYPE_CAPABILITY_NEGOTIATION,
        FRAME_TYPE_FILE_CHUNK, FRAME_TYPE_FILE_HASH, FRAME_TYPE_FILE_RESUME,
        FRAME_TYPE_FILE_TRANSFER_HEADER, FRAME_TYPE_HEARTBEAT, FRAME_TYPE_NOTIFICATION,
        FRAME_TYPE_NOTIFICATION_REPLY, MIN_SUPPORTED_PROTOCOL_VERSION,
        NOTIFICATION_APP_NAME_MAX_BYTES, NOTIFICATION_BODY_MAX_BYTES, NOTIFICATION_ICON_MAX_BYTES,
        NOTIFICATION_TITLE_MAX_BYTES, PROTOCOL_VERSION, QUICK_REPLY_TEXT_MAX_BYTES,
    };
    use openmirror_core::protocol::control::CLIPBOARD_TEXT_MAX_BYTES;
    use openmirror_core::protocol::frame::SESSION_INFO_MAX_BYTES;

    // Rust side pins the literal values the Kotlin mirror also hard-codes.
    assert_eq!(SESSION_INFO_FRAME_TYPE, 0x05);
    assert_eq!(SESSION_INFO_MAX_BYTES, 64);
    assert_eq!(CLIPBOARD_TEXT_MAX_BYTES, 262_144);
    assert_eq!(FRAME_TYPE_AUDIO, 0x06);
    assert_eq!(FRAME_TYPE_NOTIFICATION, 0x07);
    assert_eq!(FRAME_TYPE_NOTIFICATION_REPLY, 0x08);
    assert_eq!(FRAME_TYPE_FILE_TRANSFER_HEADER, 0x09);
    assert_eq!(FRAME_TYPE_FILE_CHUNK, 0x0A);
    assert_eq!(FRAME_TYPE_FILE_RESUME, 0x0B);
    assert_eq!(FRAME_TYPE_FILE_HASH, 0x0C);
    assert_eq!(FRAME_TYPE_CAPABILITY_NEGOTIATION, 0x0D);
    assert_eq!(FRAME_TYPE_HEARTBEAT, 0x0E);
    assert_eq!(FRAME_TYPE_ABR_FEEDBACK, 0x0F);
    assert_eq!(AUDIO_OPUS_SAMPLE_RATE_HZ, 48_000);
    assert_eq!(AUDIO_OPUS_FRAME_DURATION_MS, 20);
    assert_eq!(AUDIO_OPUS_MAX_BYTES, 8_192);
    assert_eq!(AUDIO_MAX_CHANNELS, 2);
    assert_eq!(NOTIFICATION_APP_NAME_MAX_BYTES, 128);
    assert_eq!(NOTIFICATION_TITLE_MAX_BYTES, 256);
    assert_eq!(NOTIFICATION_BODY_MAX_BYTES, 4096);
    assert_eq!(NOTIFICATION_ICON_MAX_BYTES, 65_536);
    assert_eq!(QUICK_REPLY_TEXT_MAX_BYTES, 4096);
    assert_eq!(FILE_CHUNK_DEFAULT_BYTES, 262_144);
    assert_eq!(FILE_CHUNK_MAX_BYTES, 262_144);
    assert_eq!(FILE_NAME_MAX_BYTES, 255);
    assert_eq!(FILE_SHA256_LEN, 32);
    assert_eq!(PROTOCOL_VERSION, 2);
    assert_eq!(MIN_SUPPORTED_PROTOCOL_VERSION, 1);
    assert_eq!(CAPABILITY_FILE_TRANSFER, 1 << 5);
    assert_eq!(CAPABILITY_DISPLAY_NAME_MAX_BYTES, 64);
    assert_eq!(ABR_MIN_BITRATE_KBPS, 1_000);
    assert_eq!(ABR_MAX_BITRATE_KBPS, 25_000);
    assert_eq!(ABR_MAX_RTT_US, 60_000_000);
    assert_eq!(ABR_MAX_DECODE_P50_US, 60_000_000);

    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent() // crates/
        .and_then(|p| p.parent()) // repo root
        .unwrap();
    let read = |p: &str| fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
    let server =
        read("android-server/server-apk/src/main/java/com/openmirror/server/SocketServer.kt");
    let protocol =
        read("android-server/server-apk/src/main/java/com/openmirror/server/WireProtocol.kt");

    for needle in [
        "internal const val SESSION_INFO_FRAME_TYPE: Int = 0x05",
        "internal const val SESSION_INFO_MAX_BYTES: Int = 64",
        "internal const val CLIPBOARD_TEXT_MAX_BYTES: Int = 262_144",
        "internal const val FRAME_TYPE_AUDIO: Int = 0x06",
        "internal const val FRAME_TYPE_NOTIFICATION: Int = 0x07",
        "internal const val FRAME_TYPE_NOTIFICATION_REPLY: Int = 0x08",
        "internal const val FRAME_TYPE_FILE_TRANSFER_HEADER: Int = 0x09",
        "internal const val FRAME_TYPE_FILE_CHUNK: Int = 0x0A",
        "internal const val FRAME_TYPE_FILE_RESUME: Int = 0x0B",
        "internal const val FRAME_TYPE_FILE_HASH: Int = 0x0C",
        "internal const val FRAME_TYPE_CAPABILITY_NEGOTIATION: Int = 0x0D",
        "internal const val FRAME_TYPE_HEARTBEAT: Int = 0x0E",
        "internal const val FRAME_TYPE_ABR_FEEDBACK: Int = 0x0F",
        "internal const val AUDIO_OPUS_SAMPLE_RATE_HZ: Int = 48_000",
        "internal const val AUDIO_OPUS_FRAME_DURATION_MS: Int = 20",
        "internal const val AUDIO_OPUS_MAX_BYTES: Int = 8_192",
        "internal const val AUDIO_MAX_CHANNELS: Int = 2",
        "internal const val NOTIFICATION_APP_NAME_MAX_BYTES: Int = 128",
        "internal const val NOTIFICATION_TITLE_MAX_BYTES: Int = 256",
        "internal const val NOTIFICATION_BODY_MAX_BYTES: Int = 4096",
        "internal const val NOTIFICATION_ICON_MAX_BYTES: Int = 65_536",
        "internal const val QUICK_REPLY_TEXT_MAX_BYTES: Int = 4096",
        "internal const val FILE_CHUNK_DEFAULT_BYTES: Int = 262_144",
        "internal const val FILE_CHUNK_MAX_BYTES: Int = 262_144",
        "internal const val FILE_NAME_MAX_BYTES: Int = 255",
        "internal const val FILE_SHA256_LEN: Int = 32",
        "internal const val PROTOCOL_VERSION: Int = 2",
        "internal const val MIN_SUPPORTED_PROTOCOL_VERSION: Int = 1",
        "internal const val CAPABILITY_FILE_TRANSFER: Int = 1 shl 5",
        "internal const val CAPABILITY_DISPLAY_NAME_MAX_BYTES: Int = 64",
        "internal const val ABR_MIN_BITRATE_KBPS: Int = 1_000",
        "internal const val ABR_MAX_BITRATE_KBPS: Int = 25_000",
        "internal const val ABR_MAX_RTT_US: Int = 60_000_000",
        "internal const val ABR_MAX_DECODE_P50_US: Int = 60_000_000",
    ] {
        assert!(
            protocol.contains(needle),
            "WireProtocol.kt: missing Rust-aligned constant `{needle}`"
        );
    }
    for needle in [
        "internal fun parseClipboardText",
        "internal fun parseClipboardEvent",
        "internal fun encodeClipboardEvent",
        "internal fun encodeAudioFrame",
        "internal fun decodeAudioFrame",
        "internal fun encodeNotification",
        "internal fun decodeNotification",
        "internal fun encodeQuickReply",
        "internal fun decodeQuickReply",
        "internal fun encodeFileTransferHeader",
        "internal fun decodeFileTransferHeader",
        "internal fun encodeFileChunk",
        "internal fun decodeFileChunk",
        "internal fun encodeFileResume",
        "internal fun decodeFileResume",
        "internal fun encodeFileHashHeader",
        "internal fun decodeFileHashHeader",
        "internal fun encodeCapabilityNegotiation",
        "internal fun decodeCapabilityNegotiation",
        "internal fun encodeHeartbeat",
        "internal fun decodeHeartbeat",
        "internal fun encodeAbrFeedback",
        "internal fun decodeAbrFeedback",
        "fun bytes(max: Int)",
        "fun string(max: Int)",
        "len > remaining().toLong()",
        "onMalformedInput(CodingErrorAction.REPORT)",
    ] {
        assert!(
            protocol.contains(needle),
            "WireProtocol.kt: missing bounded codec marker `{needle}`"
        );
    }

    // Clipboard is dispatched inside the P1 trust gate and parsed fail-closed.
    let gate = server
        .find("if (!controlAuthorized)")
        .expect("SocketServer: missing controlAuthorized gate");
    let clipboard_arm = server
        .find("5 -> { // Clipboard")
        .expect("SocketServer: missing Clipboard arm at variant 5");
    let parse_call = server
        .find("parseClipboardEvent(data)")
        .expect("SocketServer: clipboard arm must parse via parseClipboardEvent");
    assert!(
        gate < clipboard_arm && clipboard_arm < parse_call,
        "Clipboard variant 5 must sit inside the controlAuthorized gate and parse fail-closed"
    );
    assert!(
        !server.contains("5 -> { // Rekey"),
        "server-apk: stale Rekey arm at variant 5"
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
