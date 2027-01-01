//! Checks that concrete numeric constants in docs/protocol-v1.md match the Rust core.
use openmirror_core::pairing::{DEFAULT_PAIRING_TTL_SECS, MAX_PAIRING_TTL_SECS};
use openmirror_core::video::{
    BITRATE_RECOVERY_STEP, MAX_ENCODE_BIT_RATE, MIN_ENCODE_BIT_RATE, START_ENCODE_BIT_RATE,
    VIDEO_FEEDBACK_PACKET_SIZE, VIDEO_PACKET_HEADER_SIZE,
};
use openmirror_core::wire::MAX_FRAME_SIZE;

const PROTOCOL_DOC: &str = include_str!("../../../docs/protocol-v1.md");

#[test]
fn wire_frame_limits_match_protocol_doc() {
    assert_eq!(MAX_FRAME_SIZE, 16 * 1024 * 1024);
    assert!(
        PROTOCOL_DOC.contains("max payload 16 MiB."),
        "protocol doc must document the 16 MiB max frame"
    );
    assert!(
        PROTOCOL_DOC.contains("`16 MiB - 8 - 16` bytes"),
        "protocol doc must document the encrypted plaintext size limit"
    );
}

#[test]
fn pairing_ttls_match_protocol_doc() {
    assert_eq!(DEFAULT_PAIRING_TTL_SECS, 120);
    assert_eq!(MAX_PAIRING_TTL_SECS, 300);
    assert!(
        PROTOCOL_DOC.contains("default TTL 120 s, maximum 300 s"),
        "protocol doc must document the 120 s / 300 s pairing TTLs"
    );
}

#[test]
fn video_headers_and_abr_bounds_match_protocol_doc() {
    assert_eq!(VIDEO_PACKET_HEADER_SIZE, 24);
    assert!(
        PROTOCOL_DOC
            .lines()
            .any(|line| line.starts_with("24 ") && line.contains("payload")),
        "protocol doc must show the 24-byte H.264 packet header"
    );
    assert_eq!(VIDEO_FEEDBACK_PACKET_SIZE, 12);
    assert!(
        PROTOCOL_DOC.contains("fixed 12-byte"),
        "protocol doc must document the 12-byte video feedback packet"
    );

    assert_eq!(START_ENCODE_BIT_RATE, 2_000_000);
    assert_eq!(MIN_ENCODE_BIT_RATE, 400_000);
    assert_eq!(MAX_ENCODE_BIT_RATE, 6_000_000);
    assert_eq!(BITRATE_RECOVERY_STEP, 200_000);
    assert!(
        PROTOCOL_DOC.contains(
            "Bounds are start `2_000_000` bps, minimum `400_000` bps, maximum `6_000_000` bps."
        ),
        "protocol doc must document the AIMD bitrate bounds"
    );
    assert!(
        PROTOCOL_DOC.contains("`min(max, current + 200_000)`"),
        "protocol doc must document the bitrate recovery step"
    );
}
