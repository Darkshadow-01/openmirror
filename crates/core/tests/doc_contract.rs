//! Checks that concrete numeric constants in docs/protocol-v1.md match the Rust core and Kotlin protocol code.
use openmirror_core::notification::NOTIFICATION_VERSION;
use openmirror_core::pairing::{DEFAULT_PAIRING_TTL_SECS, MAX_PAIRING_TTL_SECS};
use openmirror_core::video::{
    BITRATE_RECOVERY_STEP, MAX_ENCODE_BIT_RATE, MIN_ENCODE_BIT_RATE, START_ENCODE_BIT_RATE,
    VIDEO_FEEDBACK_PACKET_SIZE, VIDEO_PACKET_HEADER_SIZE,
};
use openmirror_core::wire::{FrameKind, MAX_FRAME_SIZE};

const PROTOCOL_DOC: &str = include_str!("../../../docs/protocol-v1.md");
const KOTLIN_WIRE: &str =
    include_str!("../../../android/app/src/main/java/com/openmirror/protocol/Wire.kt");
const KOTLIN_PAIRING: &str =
    include_str!("../../../android/app/src/main/java/com/openmirror/protocol/Pairing.kt");
const KOTLIN_VIDEO: &str =
    include_str!("../../../android/app/src/main/java/com/openmirror/protocol/Video.kt");
const KOTLIN_NOTIFICATION: &str =
    include_str!("../../../android/app/src/main/java/com/openmirror/protocol/Notification.kt");
const KOTLIN_VIDEO_ENCODING: &str =
    include_str!("../../../android/app/src/main/java/com/openmirror/app/VideoEncoding.kt");

/// Collapse markdown whitespace and drop backticks before asserting prose content.
fn normalized_doc() -> String {
    PROTOCOL_DOC
        .replace('`', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Read a Kotlin `const val NAME: Type = <int literal product>` value.
fn kotlin_int_const(src: &str, name: &str) -> i64 {
    let prefix = format!("const val {name}:");
    let line = src
        .lines()
        .find_map(|line| line.trim().strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("missing Kotlin constant {name}"));
    let expr = line
        .split_once('=')
        .map(|(_, rhs)| rhs.trim())
        .unwrap_or_else(|| panic!("Kotlin constant {name} has no initializer"));
    expr.split('*')
        .map(|part| {
            part.trim()
                .replace('_', "")
                .parse::<i64>()
                .unwrap_or_else(|_| {
                    panic!("unsupported Kotlin constant expression for {name}: {expr}")
                })
        })
        .product()
}

#[test]
fn wire_frame_limits_match_protocol_doc() {
    let doc = normalized_doc();
    assert_eq!(MAX_FRAME_SIZE, 16 * 1024 * 1024);
    assert_eq!(
        kotlin_int_const(KOTLIN_WIRE, "MAX_FRAME_SIZE"),
        MAX_FRAME_SIZE as i64
    );
    assert!(
        doc.contains("max payload 16 MiB."),
        "protocol doc must document the 16 MiB max frame"
    );
    assert!(
        doc.contains("16 MiB - 8 - 16 bytes"),
        "protocol doc must document the encrypted plaintext size limit"
    );
}

#[test]
fn notification_contract_matches_protocol_doc() {
    let doc = normalized_doc();
    assert_eq!(NOTIFICATION_VERSION, 1);
    assert_eq!(
        kotlin_int_const(KOTLIN_NOTIFICATION, "NOTIFICATION_VERSION"),
        NOTIFICATION_VERSION as i64
    );
    assert_eq!(FrameKind::try_from(0x0A).unwrap(), FrameKind::Notification);
    assert!(
        doc.contains("FrameKind::Notification (0x0A)"),
        "protocol doc must document the Notification frame kind"
    );
    assert!(
        doc.contains("NOTIFICATION_VERSION = 1"),
        "protocol doc must document the Notification payload version"
    );
    assert!(
        doc.contains("auto-dismissing after about 5 seconds (5000 ms)"),
        "protocol doc must document the Host banner auto-dismiss duration"
    );
}

#[test]
fn pairing_ttls_match_protocol_doc() {
    let doc = normalized_doc();
    assert_eq!(DEFAULT_PAIRING_TTL_SECS, 120);
    assert_eq!(MAX_PAIRING_TTL_SECS, 300);
    assert_eq!(
        kotlin_int_const(KOTLIN_PAIRING, "DEFAULT_PAIRING_TTL_SECS"),
        DEFAULT_PAIRING_TTL_SECS as i64
    );
    assert_eq!(
        kotlin_int_const(KOTLIN_PAIRING, "MAX_PAIRING_TTL_SECS"),
        MAX_PAIRING_TTL_SECS as i64
    );
    assert!(
        doc.contains("default TTL 120 s, maximum 300 s"),
        "protocol doc must document the 120 s / 300 s pairing TTLs"
    );
}

#[test]
fn video_headers_and_abr_bounds_match_protocol_doc() {
    let doc = normalized_doc();
    assert_eq!(VIDEO_PACKET_HEADER_SIZE, 24);
    assert_eq!(
        kotlin_int_const(KOTLIN_VIDEO, "VIDEO_PACKET_HEADER_SIZE"),
        VIDEO_PACKET_HEADER_SIZE as i64
    );
    assert!(
        doc.contains("20 4 payload_len") && doc.contains("24 ... payload"),
        "protocol doc must show the 24-byte H.264 packet header"
    );
    assert_eq!(VIDEO_FEEDBACK_PACKET_SIZE, 12);
    assert_eq!(
        kotlin_int_const(KOTLIN_VIDEO, "VIDEO_FEEDBACK_PACKET_SIZE"),
        VIDEO_FEEDBACK_PACKET_SIZE as i64
    );
    assert!(
        doc.contains("fixed 12-byte"),
        "protocol doc must document the 12-byte video feedback packet"
    );

    assert_eq!(START_ENCODE_BIT_RATE, 2_000_000);
    assert_eq!(MIN_ENCODE_BIT_RATE, 400_000);
    assert_eq!(MAX_ENCODE_BIT_RATE, 6_000_000);
    assert_eq!(BITRATE_RECOVERY_STEP, 200_000);
    assert_eq!(
        kotlin_int_const(KOTLIN_VIDEO_ENCODING, "ENCODE_BIT_RATE"),
        START_ENCODE_BIT_RATE as i64
    );
    assert_eq!(
        kotlin_int_const(KOTLIN_VIDEO_ENCODING, "MIN_ENCODE_BIT_RATE"),
        MIN_ENCODE_BIT_RATE as i64
    );
    assert_eq!(
        kotlin_int_const(KOTLIN_VIDEO_ENCODING, "MAX_ENCODE_BIT_RATE"),
        MAX_ENCODE_BIT_RATE as i64
    );
    assert_eq!(
        kotlin_int_const(KOTLIN_VIDEO_ENCODING, "BITRATE_RECOVERY_STEP"),
        BITRATE_RECOVERY_STEP as i64
    );
    assert!(
        doc.contains("Bounds are start 2_000_000 bps, minimum 400_000 bps, maximum 6_000_000 bps."),
        "protocol doc must document the AIMD bitrate bounds"
    );
    assert!(
        doc.contains("min(max, current + 200_000)"),
        "protocol doc must document the bitrate recovery step"
    );
}
