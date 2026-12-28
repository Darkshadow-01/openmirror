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

    // Rust ControlEvent variants are append-only (Touch=0, Key=1, Scroll=2,
    // Rotate=3, Rekey=4, Clipboard=5, Text=6). The stale arm at 5 once
    // silently dropped every rekey.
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

    // Bincode video framing (FrameType::VideoFrame / FramePayload::Video are
    // both declaration index 0, Vec<u8> length is u64) is pinned by the
    // byte-exact Rust vector in WireVectorTest, not by source text.

    // G1 session-info: desktop display name frame (frame_type 0x05), same
    // envelope/key as control, surfaced only post-TOFU-trust on device.
    let enc_stream = fs::read_to_string(root.join("crates/core/src/transport/encrypted_stream.rs"))
        .expect("read encrypted_stream.rs");
    assert!(
        enc_stream.contains("send_session_info().await"),
        "desktop: session-info not sent on the USB transport"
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
/// Constant values are checked against `wire-constants.json` by the Kotlin
/// `WireConstantsTest`; this test covers codec/dispatch structure.
#[test]
fn phase2a_kotlin_mirror_and_dispatch_match_rust_contract() {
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

    assert!(
        server.contains("0, 1, 2, 3, 6, 7, 8, 9, 10 -> { // Touch / Key / Scroll / Rotate / Text / MultiTouch / DeviceControl / InputMode / RelativeMouse"),
        "USB dispatch must forward Rotate variant 3, Text/MultiTouch/DeviceControl variants 6-8, and InputMode/RelativeMouse variants 9-10 to the shell-UID injector"
    );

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
/// Kotlin `INJECTOR_TOKEN_LEN` is checked against the generated
/// `wire-constants.json` by `WireConstantsTest`.
#[test]
fn injector_port_and_token_length_match_cross_language() {
    use openmirror_core::transport::adb::{INJECTOR_PORT, INJECTOR_TOKEN_BYTES};

    assert_eq!(
        INJECTOR_TOKEN_BYTES, 32,
        "INJECTOR_TOKEN_BYTES must stay 32 bytes"
    );
    assert_eq!(INJECTOR_PORT, 7101, "INJECTOR_PORT must stay 7101");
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
        key_fn.contains("repeatCount"),
        "injectKey must pass derived repeatCount"
    );
    assert!(
        key_fn.contains("modifiers, // metaState"),
        "injectKey must pass wire modifiers as KeyEvent metaState"
    );
    assert!(
        injector.contains("fun injectText(")
            && injector.contains("android.view.KeyEvent(now, text, 0, 0)"),
        "InputInjector must inject bounded Unicode text via ACTION_MULTIPLE"
    );
    assert!(
        main.contains("command.character")
            && main.contains("command.modifiers")
            && main.contains("InputInjector.injectText("),
        "InjectorMain must forward Key character/modifiers and Text commands"
    );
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

/// Ticket #87: USB audio parity markers. Android must send encrypted Opus
/// frames on the s2d audio stream/AAD, feed both USB and LAN from one capture,
/// report honest audio capabilities, and validate ABR feedback inside the
/// trust gate. Desktop must route the same frames into the shared AudioSession.
#[test]
fn usb_audio_parity_markers_are_wired() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap();
    let read = |p: &str| fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
    let server =
        read("android-server/server-apk/src/main/java/com/openmirror/server/SocketServer.kt");
    let mirror =
        read("android-server/server-apk/src/main/java/com/openmirror/server/MirrorService.kt");
    let streamer =
        read("android-server/server-apk/src/main/java/com/openmirror/server/AudioStreamer.kt");
    let session = read("crates/desktop/src/commands/session.rs");

    for needle in [
        "fun sendAudio(frame: AudioFrame): Boolean",
        "encodeAudioFrame(frame)",
        "\"openmirror-audio\"",
        "buildAudioWireFrame",
        "handleAbrFeedbackFrame",
        "parseControlWire(frameData, FRAME_TYPE_ABR_FEEDBACK)",
        "fun reportAudioUnavailable()",
        "sendCapabilities()",
        "buildCapabilityWireFrame",
        "\"openmirror-caps\"",
    ] {
        assert!(
            server.contains(needle),
            "SocketServer.kt: missing USB audio parity marker `{needle}`"
        );
    }
    assert!(
        mirror.contains("audioAvailable = audioAvailable")
            && mirror.contains("sock.sendAudio(frame)")
            && mirror.contains("lan?.sendAudio(frame)")
            && mirror.contains("onUnavailable = { sock.reportAudioUnavailable() }")
            && mirror.contains("RECORD_AUDIO"),
        "MirrorService.kt: audio capture must feed USB+LAN and report availability honestly"
    );
    assert!(
        streamer.contains("onUnavailable?.invoke()"),
        "AudioStreamer.kt: init failure must flip the capability report off"
    );
    assert!(
        session.contains("reader.read_incoming()")
            && session.contains("AudioSession::new()")
            && session.contains("send_abr_feedback")
            && session.contains("USB_PLAYBACK_TICK"),
        "desktop session.rs: USB reader must feed AudioSession + ABR feedback"
    );
}

/// #101: USB video capability/settings parity — Android advertises sealed
/// video capabilities and its stable discovery fingerprint, accepts gated
/// 0x14 settings validated against those capabilities, and the desktop
/// tracks them per device and applies persisted prefs live.
#[test]
fn usb_video_parity_markers_are_wired() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap();
    let read = |p: &str| fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
    let server =
        read("android-server/server-apk/src/main/java/com/openmirror/server/SocketServer.kt");
    let protocol =
        read("android-server/server-apk/src/main/java/com/openmirror/server/WireProtocol.kt");
    let mirror =
        read("android-server/server-apk/src/main/java/com/openmirror/server/MirrorService.kt");
    let session = read("crates/desktop/src/commands/session.rs");
    let lan = read("crates/desktop/src/commands/continuity/lan_session.rs");
    let devices = read("crates/desktop/src/commands/devices.rs");

    for needle in [
        "private val videoCapabilities: VideoCapabilities",
        "private val deviceFingerprint: String?",
        "fun sendVideoCapabilities()",
        "fun sendDeviceIdentity()",
        "handleVideoSettingsFrame",
        "parseControlWire(frameData, FRAME_TYPE_VIDEO_SETTINGS)",
        "videoCapabilitiesSupportSettings(videoCapabilities, settings)",
        "FRAME_TYPE_BINCODE_VIDEO_CAPABILITIES: Int = 13",
        "FRAME_TYPE_BINCODE_DEVICE_IDENTITY: Int = 14",
        "FRAME_PAYLOAD_VIDEO_CAPABILITIES_VARIANT: Int = 4",
        "FRAME_PAYLOAD_DEVICE_IDENTITY_VARIANT: Int = 5",
        "CAPABILITIES_AAD",
    ] {
        assert!(
            server.contains(needle),
            "SocketServer.kt: missing USB video parity marker `{needle}`"
        );
    }
    let auth_gate = server
        .find("private fun handleVideoSettingsFrame")
        .expect("SocketServer: handleVideoSettingsFrame missing");
    let gate_slice = &server[auth_gate..server.len().min(auth_gate + 1800)];
    assert!(
        gate_slice.contains("if (!controlAuthorized)")
            && gate_slice.contains("decryptGated")
            && gate_slice.contains("decodeVideoSettings")
            && gate_slice.contains("videoCapabilitiesSupportSettings"),
        "SocketServer.kt: video settings must be TOFU-authorized, replay-checked, parsed and capability-checked"
    );
    assert!(
        protocol.contains("internal fun videoCapabilitiesSupportSettings("),
        "WireProtocol.kt: missing failure-closed capability support check"
    );
    assert!(
        mirror.contains("videoCapabilities = videoCapabilities")
            && mirror.contains("deviceFingerprint = deviceIdentity.fingerprintHex()")
            && mirror.contains("sock.onVideoSettings = { settings ->")
            && mirror.contains("usbEnc.applyVideoSettings(settings)"),
        "MirrorService.kt: USB video capabilities/settings not wired to the USB encoder"
    );
    let lan_callback = mirror
        .split("lanServer.onVideoSettings = { settings ->")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .unwrap_or("");
    assert!(
        lan_callback.contains("lanEnc.applyVideoSettings(settings)")
            && !lan_callback.contains("usbEnc"),
        "MirrorService.kt: LAN video settings must apply only to the LAN encoder"
    );
    let quic_lan =
        read("android-server/server-apk/src/main/java/com/openmirror/server/QuicLanServer.kt");
    assert!(
        quic_lan.contains("if (!session.isAuthorized()) return false")
            && quic_lan.contains("sendVideoCapabilities(this)"),
        "QuicLanServer.kt: LAN video capabilities must be authorized and resent on trust"
    );
    assert!(
        session.contains("UsbIncoming::VideoCapabilities(caps)")
            && session.contains("UsbIncoming::DeviceIdentity(fingerprint)")
            && session.contains("store_usb_video_identity")
            && session.contains("apply_usb_video_prefs")
            && session.contains("clear_usb_video_capabilities"),
        "desktop session.rs: USB video capabilities/identity/prefs not wired"
    );
    assert!(
        lan.contains("FRAME_TYPE_VIDEO_CAPABILITIES")
            && lan.contains("LanCommand::VideoSettings")
            && lan.contains("send_video_settings(&effective)"),
        "desktop lan_session.rs: LAN video capabilities/settings not wired"
    );
    assert!(
        devices.contains("supports_settings(&settings)")
            && devices.contains("send_lan_video_settings")
            && devices.contains("send_video_settings(&settings)"),
        "desktop devices.rs: prefs must validate and apply live"
    );
}

/// P0-2b: zero video/audio frames before consent on both sides — Android
/// blocks USB/LAN media until the on-device Trust action, and desktop drops
/// USB video/audio until the user verifies the SAS.
#[test]
fn zero_media_before_consent_markers_are_wired() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap();
    let read = |p: &str| fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
    let server =
        read("android-server/server-apk/src/main/java/com/openmirror/server/SocketServer.kt");
    let mirror =
        read("android-server/server-apk/src/main/java/com/openmirror/server/MirrorService.kt");
    let quic_lan =
        read("android-server/server-apk/src/main/java/com/openmirror/server/QuicLanServer.kt");
    let session = read("crates/desktop/src/commands/session.rs");
    let commands = read("crates/desktop/src/commands/mod.rs");

    assert!(
        server.contains("if (trust == null) return KNOWN_CAPABILITIES and capability != 0")
            && server.contains("if (!controlAuthorized) return false")
            && server.contains("if (!localAllows(CAPABILITY_VIDEO)) return")
            && server.contains("if (!localAllows(CAPABILITY_AUDIO)) return false"),
        "SocketServer.kt: USB media must be gated on device-side authorization"
    );
    assert!(
        mirror.contains("if (trusted) usbEnc.requestKeyFrame()")
            && mirror.contains("if (usbTrusted) encoder?.requestKeyFrame()"),
        "MirrorService.kt: keyframes must only start after device trust"
    );
    assert!(
        quic_lan.contains("if (!authorized) return false")
            && quic_lan.contains("authorized && canUse(channel) && localAllows(channel)"),
        "QuicLanServer.kt: LAN media must be gated on session authorization"
    );
    assert!(
        commands.contains("pub async fn sas_verified_for(")
            && session.contains("USB video dropped before SAS verification")
            && session.contains("USB audio dropped before authorization")
            && session.contains("sas_verified_for(&serial, ActiveTransport::Usb, generation)")
            && session.matches(".sas_verified_for(").count() >= 2,
        "desktop session.rs: USB video/audio must be dropped until desktop SAS verification"
    );
}

/// #82: Android LAN channel 3 must accept control events only after the
/// session is authorized and CAPABILITY_CONTROL was negotiated, then forward
/// bounded Touch/Key/Scroll commands through the shell-UID InjectorBridge.
#[test]
fn android_lan_control_dispatch_is_authorized_and_bounded() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap();
    let read = |p: &str| fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
    let server =
        read("android-server/server-apk/src/main/java/com/openmirror/server/QuicLanServer.kt");
    let lan_control =
        read("android-server/server-apk/src/main/java/com/openmirror/server/LanControl.kt");
    let protocol =
        read("android-server/server-apk/src/main/java/com/openmirror/server/InjectorProtocol.kt");

    let dispatch = server
        .split("private fun dispatch(")
        .nth(1)
        .and_then(|s| s.split("private fun handleFileFrame(").next())
        .expect("QuicLanServer: dispatch function missing");
    let auth = dispatch
        .find("if (!session.isAuthorized()) return")
        .expect("LAN dispatch missing authorization gate");
    let parse = dispatch
        .find("parseControlWire(")
        .expect("LAN dispatch missing envelope parse");
    let capability = dispatch
        .find("if (!session.canUse(channel)) return")
        .expect("LAN dispatch missing capability gate");
    let replay = dispatch
        .find("if (session.isReplay(channel, wire.seq)) return")
        .expect("LAN dispatch missing replay gate");
    let decrypt = dispatch
        .find("openLanPayload(")
        .expect("LAN dispatch missing AEAD decrypt");
    let commit = dispatch
        .find("session.commitSeq(channel, wire.seq)")
        .expect("LAN dispatch missing post-AEAD sequence commit");
    let control = dispatch
        .find("LanChannel.CONTROL ->")
        .expect("LAN dispatch missing CONTROL arm");
    let gate = dispatch
        .find("parseLanControlCommand(")
        .expect("LAN CONTROL arm missing bounded gate");
    let send = dispatch
        .find("InjectorBridge.send(command)")
        .expect("LAN CONTROL arm missing shell-injector forward");
    assert!(
        auth < parse
            && capability < decrypt
            && replay < decrypt
            && decrypt < commit
            && commit < control
            && control < gate
            && gate < send,
        "LAN control gates must run before decrypt and the injector forward"
    );
    for needle in [
        "if (!authorized) return",
        "if (epoch != 0) return",
        "if (capabilities and CAPABILITY_CONTROL == 0) return",
        "if (frameType != FRAME_TYPE_CONTROL_EVENT) return",
    ] {
        assert!(
            lan_control.contains(needle),
            "LanControl.kt: missing fail-closed gate `{needle}`"
        );
    }
    for needle in [
        "if (data.size != 32) return null",
        "if (data.size !in 25..29) return null",
        "if (data.size != 20) return null",
        "if (data.size < 12) return null",
        "if (len <= 0 || len > TEXT_INPUT_MAX_BYTES.toLong()) return null",
        "if (!isValidKeyModifierState(modifiers)) return null",
    ] {
        assert!(
            protocol.contains(needle),
            "InjectorProtocol.kt: missing exact control-event bound `{needle}`"
        );
    }
}

/// #96: append-only ControlEvent::MultiTouch variant 7 must stay bounded and
/// gated in Kotlin, produce multi-pointer MotionEvents in the shell injector,
/// and share the Rust golden vector with Swift.
#[test]
fn android_and_swift_multi_touch_contract_matches_rust() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap();
    let read = |p: &str| fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
    let server =
        read("android-server/server-apk/src/main/java/com/openmirror/server/SocketServer.kt");
    let wire_protocol =
        read("android-server/server-apk/src/main/java/com/openmirror/server/WireProtocol.kt");
    let injector_protocol =
        read("android-server/server-apk/src/main/java/com/openmirror/server/InjectorProtocol.kt");
    let planner =
        read("android-server/server-apk/src/main/java/com/openmirror/server/MultiTouchPlanner.kt");
    let injector =
        read("android-server/server-apk/src/main/java/com/openmirror/server/InputInjector.kt");
    let injector_main =
        read("android-server/server-apk/src/main/java/com/openmirror/server/InjectorMain.kt");
    let swift_codec = read("ios-app/OpenMirrorApp/Protocol/MultiTouchCodec.swift");
    let swift_tests = read("ios-app/OpenMirrorAppTests/MultiTouchCodecTests.swift");
    let vectors: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(root.join("crates/core/tests/crypto-vectors.json")).unwrap(),
    )
    .unwrap();

    assert!(
        server.contains("0, 1, 2, 3, 6, 7, 8, 9, 10 ->"),
        "SocketServer: Rotate variant 3, MultiTouch/DeviceControl variants 7-8, and InputMode/RelativeMouse variants 9-10 must share the authorized injection arm"
    );
    assert!(
        injector_main.contains("is InjectionCommand.MultiTouch ->")
            && injector_main.contains("InputInjector.injectMultiTouch(command.pointers)"),
        "InjectorMain: MultiTouch IPC command must dispatch to injectMultiTouch"
    );
    for needle in [
        "internal const val MULTI_TOUCH_VARIANT: Int = 7",
        "internal const val MULTI_TOUCH_MAX_POINTERS: Int = 10",
        "internal const val MULTI_TOUCH_MAX_POINTER_ID: Int = 31",
    ] {
        assert!(
            wire_protocol.contains(needle),
            "WireProtocol.kt: missing `{needle}`"
        );
    }
    for needle in [
        "internal fun parseMultiTouchEvent",
        "internal fun encodeMultiTouchEvent",
        "internal fun isValidMultiTouchPointers",
        "private const val TYPE_MULTI_TOUCH = 4",
        "data class MultiTouch(val pointers: List<TouchPointer>)",
        "7 -> { // MultiTouch",
        "private const val TYPE_DEVICE_CONTROL = 5",
        "data class DeviceControl(val action: Int)",
        "8 -> { // DeviceControl",
    ] {
        assert!(
            injector_protocol.contains(needle),
            "InjectorProtocol.kt: missing `{needle}`"
        );
    }
    for needle in [
        "fun injectTouch(action: Int, x: Float, y: Float)",
        "fun injectMultiTouch(pointers: List<TouchPointer>)",
        "MotionEvent.ACTION_POINTER_DOWN",
        "MotionEvent.ACTION_POINTER_UP",
        "MotionEvent.ACTION_POINTER_INDEX_SHIFT",
        "InputDevice.SOURCE_TOUCHSCREEN",
        "multiTouchPlanner.plan(pointers)",
    ] {
        assert!(
            injector.contains(needle),
            "InputInjector.kt: missing `{needle}`"
        );
    }
    for needle in [
        "enum class TouchFrameAction",
        "POINTER_DOWN",
        "POINTER_UP",
        "ACTION_CANCEL",
    ] {
        assert!(
            planner.contains(needle),
            "MultiTouchPlanner.kt: missing `{needle}`"
        );
    }
    for needle in [
        "static let variant: UInt32 = 7",
        "static let maxPointers: Int = 10",
        "static let maxPointerId: Int = 31",
        "static func encode(_ event: MultiTouchEvent) -> Data?",
        "static func decode(_ data: Data) -> MultiTouchEvent?",
    ] {
        assert!(
            swift_codec.contains(needle),
            "MultiTouchCodec.swift: missing `{needle}`"
        );
    }
    let golden = vectors["multi_touch_plaintext_base64"]
        .as_str()
        .expect("crypto-vectors.json missing multi_touch_plaintext_base64");
    assert!(
        swift_tests.contains(golden),
        "MultiTouchCodecTests.swift is stale — embed {golden}"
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

/// Generated wire constants have synced copies (Rust source of truth + APK
/// test resources); a stale Android copy would let Kotlin drift silently.
#[test]
fn wire_constant_copies_stay_byte_identical() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent() // crates/
        .and_then(|p| p.parent()) // repo root
        .unwrap();
    let copies = [
        "crates/core/tests/wire-constants.json",
        "android-server/server-apk/src/test/resources/wire-constants.json",
    ];
    let canonical = fs::read(root.join(copies[0])).expect("read canonical wire-constants.json");
    for path in &copies[1..] {
        let bytes = fs::read(root.join(path)).unwrap_or_else(|e| panic!("read {path}: {e}"));
        assert_eq!(
            canonical, bytes,
            "{path} is stale — re-sync it from crates/core/tests/wire-constants.json"
        );
    }
}

/// #104: optional physical HID mode must stay behind the helper token auth,
/// trusted-session dispatch, and destroy devices on disable/disconnect.
#[test]
fn android_uhid_input_contract_matches_rust() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap();
    let read = |p: &str| fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
    let server =
        read("android-server/server-apk/src/main/java/com/openmirror/server/SocketServer.kt");
    let protocol =
        read("android-server/server-apk/src/main/java/com/openmirror/server/InjectorProtocol.kt");
    let injector_main =
        read("android-server/server-apk/src/main/java/com/openmirror/server/InjectorMain.kt");
    let bridge =
        read("android-server/server-apk/src/main/java/com/openmirror/server/InjectorBridge.kt");
    let uhid = read("android-server/server-apk/src/main/java/com/openmirror/server/UhidInput.kt");
    let lan =
        read("android-server/server-apk/src/main/java/com/openmirror/server/QuicLanServer.kt");

    for needle in [
        "private const val TYPE_INPUT_MODE = 7",
        "private const val TYPE_RELATIVE_MOUSE = 8",
        "data class InputMode(val mode: Int)",
        "data class RelativeMouse(val dx: Int, val dy: Int, val buttons: Int)",
        "9 -> { // InputMode",
        "10 -> { // RelativeMouse",
        "internal const val INPUT_MODE_UHID = 1",
        "internal const val INPUT_MODE_INJECTED = 0",
    ] {
        assert!(
            protocol.contains(needle),
            "InjectorProtocol.kt: missing `{needle}`"
        );
    }
    assert!(
        injector_main.contains("is InjectionCommand.InputMode ->")
            && injector_main.contains("is InjectionCommand.RelativeMouse ->")
            && injector_main.contains("UhidInput.setMode(command.mode)")
            && injector_main.contains("UhidInput.mouse(command.dx, command.dy, command.buttons)")
            && injector_main.contains("UhidInput.disable()"),
        "InjectorMain: UHID/IPC dispatch and disconnect cleanup missing"
    );
    assert!(
        injector_main.contains("if (!UhidInput.key(command.keycode, command.action))"),
        "InjectorMain: UHID key fallback to injected input missing"
    );
    assert!(
        bridge.contains("fun resetInputMode()")
            && bridge.contains("syncedInputMode != desiredInputMode")
            && bridge.contains("InjectionCommand.InputMode(desiredInputMode)"),
        "InjectorBridge: UHID restore/reset path missing"
    );
    assert!(
        server.contains("InjectorBridge.resetInputMode()"),
        "SocketServer: trusted-session loss must reset UHID"
    );
    assert!(
        lan.contains("InjectorBridge.resetInputMode()"),
        "QuicLanServer: LAN session close must reset UHID"
    );
    for needle in [
        "/dev/uhid",
        "internal const val UHID_DESTROY = 1",
        "internal const val UHID_CREATE2 = 11",
        "internal const val UHID_INPUT2 = 12",
        "internal class UhidController",
        "fun enable(): Boolean",
        "fun disable()",
        "fun key(keycode: Int, action: Int): Boolean",
        "fun mouse(dx: Int, dy: Int, buttons: Int): Boolean",
        "internal fun hidKeyUsage(keycode: Int): Int?",
        "internal fun hidModifierBit(keycode: Int): Int",
    ] {
        assert!(uhid.contains(needle), "UhidInput.kt: missing `{needle}`");
    }
}
