// Phase 2a wire protocol extension tests: append-only variants, strict
// bounds (checked before allocation), and fail-closed parsing.

use openmirror_core::protocol::continuity::*;
use openmirror_core::protocol::control::{
    parse_clipboard_event, validate_clipboard_text, ClipboardEvent, ControlEvent,
    CLIPBOARD_TEXT_MAX_BYTES,
};
use openmirror_core::protocol::control::{
    parse_multi_touch_event, validate_multi_touch_event, KeyAction, KeyEvent, MultiTouchEvent,
    RekeyEvent, RotateEvent, ScrollEvent, TouchAction, TouchEvent, TouchPointer,
    MULTI_TOUCH_MAX_POINTERS, MULTI_TOUCH_MAX_POINTER_ID, MULTI_TOUCH_VARIANT,
};
use openmirror_core::protocol::frame::{
    parse_session_info_name, Frame, FramePayload, FrameType, SESSION_INFO_FRAME_TYPE,
    SESSION_INFO_MAX_BYTES,
};
use openmirror_core::protocol::frame_codec::FrameDecoder;

fn sample_audio() -> AudioFrame {
    AudioFrame {
        seq: 7,
        timestamp_us: 140_000,
        sample_rate_hz: AUDIO_OPUS_SAMPLE_RATE_HZ,
        channels: 1,
        opus: vec![0x4F, 0x70, 0x75, 0x73],
    }
}

fn sample_notification() -> NotificationMessage {
    NotificationMessage {
        id: 42,
        app_name: "Messages".into(),
        title: "Alice".into(),
        body: "Hello — 你好".into(),
        timestamp_ms: 1_700_000_000_000,
        supports_quick_reply: true,
        icon: Some(vec![0x89, 0x50, 0x4E, 0x47]),
    }
}

fn sample_file_header() -> FileTransferHeader {
    FileTransferHeader {
        transfer_id: 9,
        file_name: "report-2026.pdf".into(),
        total_size: 1_048_576,
        chunk_size: FILE_CHUNK_DEFAULT_BYTES as u32,
        resume_offset: 262_144,
        sha256: [0xAB; FILE_SHA256_LEN],
    }
}

#[test]
fn clipboard_is_appended_as_variant_five() {
    let event = ControlEvent::Clipboard(ClipboardEvent {
        text: "héllo 🚀".into(),
    });
    let bytes = bincode::serialize(&event).unwrap();
    assert_eq!(u32::from_le_bytes(bytes[..4].try_into().unwrap()), 5);
    let parsed: ControlEvent = bincode::deserialize(&bytes).unwrap();
    assert_eq!(parsed, event);
}

#[test]
fn clipboard_cap_is_utf8_bytes_inclusive_and_fail_closed() {
    let at_cap = "a".repeat(CLIPBOARD_TEXT_MAX_BYTES);
    assert!(validate_clipboard_text(&at_cap).is_ok());
    assert!(validate_clipboard_text(&"a".repeat(CLIPBOARD_TEXT_MAX_BYTES + 1)).is_err());
    assert!(validate_clipboard_text("").is_err());
    // Multi-byte chars count as UTF-8 bytes, not chars.
    let multibyte_at_cap = "é".repeat(CLIPBOARD_TEXT_MAX_BYTES / 2);
    assert_eq!(multibyte_at_cap.len(), CLIPBOARD_TEXT_MAX_BYTES);
    assert!(validate_clipboard_text(&multibyte_at_cap).is_ok());
    let multibyte_over = "é".repeat(CLIPBOARD_TEXT_MAX_BYTES / 2 + 1);
    assert!(validate_clipboard_text(&multibyte_over).is_err());
}

#[test]
fn clipboard_bounded_parser_rejects_before_allocation() {
    // Variant 5 + u64 length huge, followed by no bytes. Parsing must check
    // the cap/remaining length before copying anything.
    let mut hostile = Vec::new();
    hostile.extend_from_slice(&5u32.to_le_bytes());
    hostile.extend_from_slice(&(u64::MAX / 2).to_le_bytes());
    assert!(parse_clipboard_event(&hostile).is_err());

    let mut over_cap = Vec::new();
    over_cap.extend_from_slice(&5u32.to_le_bytes());
    over_cap.extend_from_slice(&((CLIPBOARD_TEXT_MAX_BYTES as u64) + 1).to_le_bytes());
    over_cap.resize(over_cap.len() + CLIPBOARD_TEXT_MAX_BYTES + 1, b'a');
    assert!(parse_clipboard_event(&over_cap).is_err());

    let mut valid = Vec::new();
    valid.extend_from_slice(&5u32.to_le_bytes());
    valid.extend_from_slice(&4u64.to_le_bytes());
    valid.extend_from_slice(b"clip");
    assert_eq!(parse_clipboard_event(&valid).unwrap(), "clip");

    // Wrong variant / invalid UTF-8 / trailing byte / empty all fail.
    let mut wrong_variant = valid.clone();
    wrong_variant[..4].copy_from_slice(&4u32.to_le_bytes());
    assert!(parse_clipboard_event(&wrong_variant).is_err());
    let mut bad_utf8 = valid.clone();
    bad_utf8[12..14].copy_from_slice(&[0xC3, 0x28]);
    assert!(parse_clipboard_event(&bad_utf8).is_err());
    let mut trailing = valid.clone();
    trailing.push(0);
    assert!(parse_clipboard_event(&trailing).is_err());
    let mut empty = Vec::new();
    empty.extend_from_slice(&5u32.to_le_bytes());
    empty.extend_from_slice(&0u64.to_le_bytes());
    assert!(parse_clipboard_event(&empty).is_err());
}

#[test]
fn frame_decoder_preflights_clipboard_length_without_allocating() {
    // bincode Frame: FrameType::ControlEvent (index 1), seq, ts, stream_id,
    // FramePayload::Control (index 1), ControlEvent variant 5, then a hostile
    // u64 string length with no payload bytes. Must fail closed, not OOM.
    let mut frame = Vec::new();
    frame.extend_from_slice(&1u32.to_le_bytes());
    frame.extend_from_slice(&1u64.to_le_bytes());
    frame.extend_from_slice(&0u64.to_le_bytes());
    frame.extend_from_slice(&2u32.to_le_bytes());
    frame.extend_from_slice(&1u32.to_le_bytes());
    frame.extend_from_slice(&5u32.to_le_bytes());
    frame.extend_from_slice(&(u64::MAX / 2).to_le_bytes());
    let mut wire = Vec::new();
    wire.extend_from_slice(&(frame.len() as u32).to_le_bytes());
    wire.extend_from_slice(&frame);

    let mut decoder = FrameDecoder::new();
    decoder.feed(&wire);
    assert!(decoder.try_decode().is_err());
}

#[test]
fn session_info_type_and_name_bounds_match_kotlin() {
    assert_eq!(SESSION_INFO_FRAME_TYPE, 0x05);
    assert_eq!(SESSION_INFO_MAX_BYTES, 64);
    assert_eq!(FrameType::try_from(0x05).unwrap(), FrameType::SessionInfo);
    for (raw, ty) in [
        (0x06, FrameType::AudioFrame),
        (0x07, FrameType::Notification),
        (0x08, FrameType::NotificationReply),
        (0x09, FrameType::FileTransferHeader),
        (0x0A, FrameType::FileChunk),
        (0x0B, FrameType::FileResume),
        (0x0C, FrameType::FileHash),
        (0x0D, FrameType::CapabilityNegotiation),
        (0x0E, FrameType::Heartbeat),
        (0x0F, FrameType::AbrFeedback),
    ] {
        assert_eq!(FrameType::try_from(raw).unwrap(), ty);
    }
    assert!(FrameType::try_from(0x04).is_err());

    assert_eq!(parse_session_info_name(b"Laptop-42").unwrap(), "Laptop-42");
    assert_eq!(
        parse_session_info_name("é".repeat(32).as_bytes())
            .unwrap()
            .len(),
        64
    );
    assert!(parse_session_info_name(b"").is_err());
    assert!(parse_session_info_name(&[b'a'; 65]).is_err());
    assert!(parse_session_info_name(b"   ").is_err());
    assert!(parse_session_info_name(&[0xC3, 0x28]).is_err());
    assert!(parse_session_info_name(b"bad\x07name").is_err());
}

#[test]
fn message_types_round_trip_strictly() {
    macro_rules! check {
        ($value:expr, $ty:ty) => {{
            let value: $ty = $value;
            let bytes = value.encode().unwrap();
            assert_eq!(value, <$ty>::decode(&bytes).unwrap());
            // Truncation at every prefix fails closed.
            for cut in 0..bytes.len() {
                assert!(
                    <$ty>::decode(&bytes[..cut]).is_err(),
                    "accepted truncated {} at {cut}",
                    stringify!($ty)
                );
            }
            // Trailing bytes fail closed.
            let mut extra = bytes.clone();
            extra.push(0);
            assert!(<$ty>::decode(&extra).is_err());
        }};
    }

    check!(sample_audio(), AudioFrame);
    check!(sample_notification(), NotificationMessage);
    check!(
        QuickReply {
            notification_id: 42,
            text: "On my way".into()
        },
        QuickReply
    );
    check!(sample_file_header(), FileTransferHeader);
    check!(
        FileChunk {
            transfer_id: 9,
            offset: 0,
            data: vec![0xDE, 0xAD, 0xBE, 0xEF]
        },
        FileChunk
    );
    check!(
        FileResume {
            transfer_id: 9,
            next_offset: 65_536
        },
        FileResume
    );
    check!(
        FileHashHeader {
            transfer_id: 9,
            offset: 1_048_576,
            sha256: [0xCD; FILE_SHA256_LEN]
        },
        FileHashHeader
    );
    check!(
        CapabilityNegotiation {
            protocol_version: PROTOCOL_VERSION,
            capabilities: CAPABILITY_VIDEO | CAPABILITY_CONTROL | CAPABILITY_CLIPBOARD,
            display_name: "Workstation".into()
        },
        CapabilityNegotiation
    );
    check!(
        Heartbeat {
            seq: 11,
            timestamp_us: 123_456_789,
            reply_to: Some(10)
        },
        Heartbeat
    );
    check!(
        AbrFeedback {
            seq: 12,
            rtt_us: 15_000,
            decode_p50_us: 8_000,
            target_bitrate_kbps: 12_000
        },
        AbrFeedback
    );
}

#[test]
fn audio_frame_bounds_fail_closed() {
    let mut audio = sample_audio();
    audio.opus = vec![0; AUDIO_OPUS_MAX_BYTES + 1];
    assert!(audio.validate().is_err());
    assert!(audio.encode().is_err());
    // Oversized length prefix must be rejected before allocation.
    let mut bytes = sample_audio().encode().unwrap();
    bytes[8 + 8 + 4 + 1..8 + 8 + 4 + 1 + 8]
        .copy_from_slice(&((AUDIO_OPUS_MAX_BYTES as u64) + 1).to_le_bytes());
    assert!(AudioFrame::decode(&bytes).is_err());

    for mutate in [
        |a: &mut AudioFrame| a.sample_rate_hz = 44_100,
        |a: &mut AudioFrame| a.channels = 0,
        |a: &mut AudioFrame| a.channels = AUDIO_MAX_CHANNELS + 1,
        |a: &mut AudioFrame| a.opus.clear(),
    ] {
        let mut a = sample_audio();
        mutate(&mut a);
        assert!(a.validate().is_err());
    }
}

#[test]
fn notification_and_reply_bounds_fail_closed() {
    let mut n = sample_notification();
    n.app_name = String::new();
    assert!(n.validate().is_err());
    n = sample_notification();
    n.app_name = "a".repeat(NOTIFICATION_APP_NAME_MAX_BYTES + 1);
    assert!(n.validate().is_err());
    n = sample_notification();
    n.title = "t".repeat(NOTIFICATION_TITLE_MAX_BYTES + 1);
    assert!(n.validate().is_err());
    n = sample_notification();
    n.body = "b".repeat(NOTIFICATION_BODY_MAX_BYTES + 1);
    assert!(n.validate().is_err());
    n = sample_notification();
    n.icon = Some(vec![0; NOTIFICATION_ICON_MAX_BYTES + 1]);
    assert!(n.validate().is_err());
    n = sample_notification();
    n.icon = Some(Vec::new());
    assert!(n.validate().is_err());

    let ok_at_cap = NotificationMessage {
        app_name: "a".repeat(NOTIFICATION_APP_NAME_MAX_BYTES),
        title: "t".repeat(NOTIFICATION_TITLE_MAX_BYTES),
        body: "b".repeat(NOTIFICATION_BODY_MAX_BYTES),
        icon: None,
        ..sample_notification()
    };
    assert!(ok_at_cap.validate().is_ok());

    let reply = QuickReply {
        notification_id: 1,
        text: "x".repeat(QUICK_REPLY_TEXT_MAX_BYTES + 1),
    };
    assert!(reply.validate().is_err());
    let empty_reply = QuickReply {
        notification_id: 1,
        text: String::new(),
    };
    assert!(empty_reply.validate().is_err());
}

#[test]
fn file_transfer_bounds_fail_closed() {
    let mut h = sample_file_header();
    h.file_name.clear();
    assert!(h.validate().is_err());
    h = sample_file_header();
    h.file_name = "x".repeat(FILE_NAME_MAX_BYTES + 1);
    assert!(h.validate().is_err());
    h = sample_file_header();
    h.file_name = "../escape".into();
    assert!(h.validate().is_err());
    h = sample_file_header();
    h.file_name = "bad\x00name".into();
    assert!(h.validate().is_err());
    h = sample_file_header();
    h.chunk_size = 0;
    assert!(h.validate().is_err());
    h = sample_file_header();
    h.chunk_size = FILE_CHUNK_MAX_BYTES as u32 + 1;
    assert!(h.validate().is_err());
    h = sample_file_header();
    h.resume_offset = h.total_size + 1;
    assert!(h.validate().is_err());
    h = sample_file_header();
    h.total_size = 0;
    h.resume_offset = 0;
    assert!(h.validate().is_ok());

    let empty_chunk = FileChunk {
        transfer_id: 1,
        offset: 0,
        data: Vec::new(),
    };
    assert!(empty_chunk.validate().is_err());
    let over_chunk = FileChunk {
        transfer_id: 1,
        offset: 0,
        data: vec![0; FILE_CHUNK_MAX_BYTES + 1],
    };
    assert!(over_chunk.validate().is_err());
    assert!(over_chunk.encode().is_err());
    let wrap = FileChunk {
        transfer_id: 1,
        offset: u64::MAX,
        data: vec![1],
    };
    assert!(wrap.validate().is_err());
}

#[test]
fn capability_and_abr_bounds_fail_closed() {
    let mut cap = CapabilityNegotiation {
        protocol_version: PROTOCOL_VERSION,
        capabilities: CAPABILITY_VIDEO | CAPABILITY_AUDIO,
        display_name: "Laptop".into(),
    };
    assert!(cap.validate().is_ok());
    cap.protocol_version = PROTOCOL_VERSION + 1;
    assert!(cap.validate().is_err());
    cap.protocol_version = 0;
    assert!(cap.validate().is_err());
    cap.protocol_version = PROTOCOL_VERSION;
    cap.capabilities = 1 << 31;
    assert!(cap.validate().is_err());
    cap.capabilities = 0;
    assert!(cap.validate().is_ok());
    cap.display_name = "x".repeat(CAPABILITY_DISPLAY_NAME_MAX_BYTES + 1);
    assert!(cap.validate().is_err());

    let remote = CapabilityNegotiation {
        protocol_version: PROTOCOL_VERSION - 1,
        capabilities: CAPABILITY_VIDEO | CAPABILITY_NOTIFICATIONS,
        display_name: "Phone".into(),
    };
    let local = CapabilityNegotiation {
        protocol_version: PROTOCOL_VERSION,
        capabilities: CAPABILITY_VIDEO | CAPABILITY_AUDIO,
        display_name: "Desktop".into(),
    };
    assert_eq!(
        negotiate_capabilities(&local, &remote).unwrap(),
        CAPABILITY_VIDEO
    );

    let mut abr = AbrFeedback {
        seq: 1,
        rtt_us: 15_000,
        decode_p50_us: 8_000,
        target_bitrate_kbps: ABR_MIN_BITRATE_KBPS,
    };
    assert!(abr.validate().is_ok());
    abr.target_bitrate_kbps = ABR_MAX_BITRATE_KBPS;
    assert!(abr.validate().is_ok());
    abr.target_bitrate_kbps = ABR_MIN_BITRATE_KBPS - 1;
    assert!(abr.validate().is_err());
    abr.target_bitrate_kbps = ABR_MAX_BITRATE_KBPS + 1;
    assert!(abr.validate().is_err());
    abr.target_bitrate_kbps = 8_000;
    abr.rtt_us = ABR_MAX_RTT_US + 1;
    assert!(abr.validate().is_err());
    abr.rtt_us = 10_000;
    abr.decode_p50_us = ABR_MAX_DECODE_P50_US + 1;
    assert!(abr.validate().is_err());
}

#[test]
fn draft_stream_ids_match_phase_two_table() {
    assert_eq!(STREAM_ID_HANDSHAKE, 0);
    assert_eq!(STREAM_ID_VIDEO, 1);
    assert_eq!(STREAM_ID_AUDIO, 2);
    assert_eq!(STREAM_ID_INPUT_CONTROL, 3);
    assert_eq!(STREAM_ID_CLIPBOARD, 4);
    assert_eq!(STREAM_ID_NOTIFICATIONS, 5);
    assert_eq!(STREAM_ID_FILE_TRANSFER, 6);
}

#[test]
fn frame_decoder_round_trips_all_control_variants() {
    let events = vec![
        ControlEvent::Touch(TouchEvent {
            pointer_id: 1,
            action: TouchAction::Down,
            x: 10.0,
            y: 20.0,
            pressure: 1.0,
            timestamp_us: 30,
        }),
        ControlEvent::Key(KeyEvent {
            keycode: 4,
            action: KeyAction::Up,
            character: Some('a'),
            modifiers: 1,
            timestamp_us: 2,
        }),
        ControlEvent::Key(KeyEvent {
            keycode: 3,
            action: KeyAction::Down,
            character: None,
            modifiers: 0,
            timestamp_us: 3,
        }),
        ControlEvent::Scroll(ScrollEvent {
            hscroll: 0.0,
            vscroll: -1.5,
            timestamp_us: 4,
        }),
        ControlEvent::Rotate(RotateEvent {
            rotation: 90,
            timestamp_us: 5,
        }),
        ControlEvent::Rekey(RekeyEvent { new_epoch: 7 }),
        ControlEvent::Clipboard(ClipboardEvent {
            text: "frame clipboard".into(),
        }),
        ControlEvent::Text(openmirror_core::protocol::control::TextEvent {
            text: "frame text 🚀".into(),
        }),
        ControlEvent::MultiTouch(MultiTouchEvent {
            pointers: vec![
                TouchPointer {
                    pointer_id: 0,
                    action: TouchAction::Down,
                    x: 10.0,
                    y: 20.0,
                    pressure: 1.0,
                },
                TouchPointer {
                    pointer_id: 1,
                    action: TouchAction::Down,
                    x: 30.0,
                    y: 40.0,
                    pressure: 0.5,
                },
            ],
            timestamp_us: 6,
        }),
    ];

    for (i, event) in events.into_iter().enumerate() {
        let frame = Frame {
            frame_type: FrameType::ControlEvent,
            seq: i as u64,
            timestamp_us: 100 + i as u64,
            stream_id: 2,
            payload: FramePayload::Control(event.clone()),
        };
        let payload = bincode::serialize(&frame).unwrap();
        let mut wire = Vec::new();
        wire.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        wire.extend_from_slice(&payload);
        let mut decoder = FrameDecoder::new();
        decoder.feed(&wire);
        let decoded = decoder.try_decode();
        if decoded.is_err() {
            panic!("variant {i}: {decoded:?} bytes={:02x?}", payload);
        }
        assert_eq!(decoded.unwrap(), Some(frame));
    }
}

#[test]
fn wire_readers_reject_hostile_lengths_before_allocating() {
    // Every variable-length field is capped by its reader before allocation.
    // Hostile u64 length followed by no data must error without OOM.
    fn hostile(prefix: &[u8]) -> Vec<u8> {
        let mut v = prefix.to_vec();
        v.extend_from_slice(&(u64::MAX / 2).to_le_bytes());
        v
    }
    assert!(NotificationMessage::decode(&hostile(&[0u8; 8])).is_err());
    assert!(QuickReply::decode(&hostile(&[0u8; 8])).is_err());
    assert!(FileTransferHeader::decode(&hostile(&[0u8; 8])).is_err());
    assert!(FileChunk::decode(&hostile(&[0u8; 16])).is_err());
    assert!(CapabilityNegotiation::decode(&hostile(&[0u8; 6])).is_err());

    // Invalid UTF-8 in a capped string field fails closed.
    let mut bad_name = Vec::new();
    bad_name.extend_from_slice(&9u64.to_le_bytes());
    bad_name.extend_from_slice(&[0xFF, 0xFE, 0xFD, 0, 0, 0, 0, 0, 0]);
    assert!(QuickReply::decode(&bad_name).is_err());
}

fn sample_multi_touch() -> MultiTouchEvent {
    MultiTouchEvent {
        pointers: vec![
            TouchPointer {
                pointer_id: 0,
                action: TouchAction::Move,
                x: 100.0,
                y: 200.0,
                pressure: 0.75,
            },
            TouchPointer {
                pointer_id: 1,
                action: TouchAction::Move,
                x: 300.0,
                y: 400.0,
                pressure: 0.5,
            },
        ],
        timestamp_us: 123_456,
    }
}

#[test]
fn multi_touch_is_appended_as_variant_seven_and_round_trips() {
    assert_eq!(MULTI_TOUCH_VARIANT, 7);
    assert_eq!(MULTI_TOUCH_MAX_POINTERS, 10);
    assert_eq!(MULTI_TOUCH_MAX_POINTER_ID, 31);
    let event = sample_multi_touch();
    validate_multi_touch_event(&event).unwrap();
    let bytes = bincode::serialize(&ControlEvent::MultiTouch(event.clone())).unwrap();
    assert_eq!(u32::from_le_bytes(bytes[..4].try_into().unwrap()), 7);
    // [variant 7][count 8][2 pointers * 20][timestamp 8] = 60 bytes
    assert_eq!(bytes.len(), 4 + 8 + 2 * 20 + 8);
    assert_eq!(u64::from_le_bytes(bytes[4..12].try_into().unwrap()), 2);
    let parsed: ControlEvent = bincode::deserialize(&bytes).unwrap();
    assert_eq!(parsed, ControlEvent::MultiTouch(event.clone()));
    assert_eq!(parse_multi_touch_event(&bytes).unwrap(), event);
}

#[test]
fn multi_touch_bounds_fail_closed() {
    let mut event = sample_multi_touch();
    event.pointers.clear();
    assert!(validate_multi_touch_event(&event).is_err());

    let mut too_many = sample_multi_touch();
    too_many.pointers = (0..=MULTI_TOUCH_MAX_POINTERS as i32)
        .map(|id| TouchPointer {
            pointer_id: id,
            action: TouchAction::Down,
            x: 1.0,
            y: 2.0,
            pressure: 1.0,
        })
        .collect();
    assert!(validate_multi_touch_event(&too_many).is_err());

    let mut dup = sample_multi_touch();
    dup.pointers[1].pointer_id = dup.pointers[0].pointer_id;
    assert!(validate_multi_touch_event(&dup).is_err());

    for mutate in [
        |e: &mut MultiTouchEvent| e.pointers[0].pointer_id = -1,
        |e: &mut MultiTouchEvent| e.pointers[0].pointer_id = MULTI_TOUCH_MAX_POINTER_ID + 1,
        |e: &mut MultiTouchEvent| e.pointers[0].x = -1.0,
        |e: &mut MultiTouchEvent| e.pointers[0].y = f32::NAN,
        |e: &mut MultiTouchEvent| e.pointers[0].x = f32::INFINITY,
        |e: &mut MultiTouchEvent| e.pointers[0].pressure = -0.1,
        |e: &mut MultiTouchEvent| e.pointers[0].pressure = 1.1,
        |e: &mut MultiTouchEvent| e.pointers[0].pressure = f32::NAN,
    ] {
        let mut e = sample_multi_touch();
        mutate(&mut e);
        assert!(validate_multi_touch_event(&e).is_err());
        let bytes = bincode::serialize(&ControlEvent::MultiTouch(e)).unwrap();
        assert!(parse_multi_touch_event(&bytes).is_err());
    }
}

#[test]
fn multi_touch_parser_rejects_malformed_and_oversized_inputs() {
    let valid = bincode::serialize(&ControlEvent::MultiTouch(sample_multi_touch())).unwrap();
    assert_eq!(
        parse_multi_touch_event(&valid).unwrap(),
        sample_multi_touch()
    );

    // Wrong variant, truncation at every prefix, trailing byte, hostile counts.
    let mut wrong_variant = valid.clone();
    wrong_variant[..4].copy_from_slice(&5u32.to_le_bytes());
    assert!(parse_multi_touch_event(&wrong_variant).is_err());
    for cut in 0..valid.len() {
        assert!(
            parse_multi_touch_event(&valid[..cut]).is_err(),
            "accepted truncated multi-touch at {cut}"
        );
    }
    let mut trailing = valid.clone();
    trailing.push(0);
    assert!(parse_multi_touch_event(&trailing).is_err());

    let mut zero_count = valid.clone();
    zero_count[4..12].copy_from_slice(&0u64.to_le_bytes());
    assert!(parse_multi_touch_event(&zero_count).is_err());
    let mut over_cap = valid.clone();
    over_cap[4..12].copy_from_slice(&((MULTI_TOUCH_MAX_POINTERS as u64) + 1).to_le_bytes());
    assert!(parse_multi_touch_event(&over_cap).is_err());
    let mut hostile_count = valid.clone();
    hostile_count[4..12].copy_from_slice(&(u64::MAX / 2).to_le_bytes());
    assert!(parse_multi_touch_event(&hostile_count).is_err());

    // Invalid action enum tag inside a pointer.
    let mut bad_action = valid.clone();
    bad_action[16..20].copy_from_slice(&4u32.to_le_bytes());
    assert!(parse_multi_touch_event(&bad_action).is_err());
}

#[test]
fn frame_decoder_preflights_multi_touch_count_without_allocating() {
    // bincode Frame: FrameType::ControlEvent (index 1), seq, ts, stream_id,
    // FramePayload::Control (index 1), ControlEvent variant 7, hostile u64
    // pointer count with no pointer bytes. Must reject before allocating.
    let mut frame = Vec::new();
    frame.extend_from_slice(&1u32.to_le_bytes());
    frame.extend_from_slice(&1u64.to_le_bytes());
    frame.extend_from_slice(&0u64.to_le_bytes());
    frame.extend_from_slice(&2u32.to_le_bytes());
    frame.extend_from_slice(&1u32.to_le_bytes());
    frame.extend_from_slice(&7u32.to_le_bytes());
    frame.extend_from_slice(&(u64::MAX / 2).to_le_bytes());
    let mut wire = Vec::new();
    wire.extend_from_slice(&(frame.len() as u32).to_le_bytes());
    wire.extend_from_slice(&frame);

    let mut decoder = FrameDecoder::new();
    decoder.feed(&wire);
    assert!(decoder.try_decode().is_err());

    // Valid multi-touch inside a bincode Frame round-trips through FrameDecoder.
    let event = ControlEvent::MultiTouch(sample_multi_touch());
    let frame = Frame {
        frame_type: FrameType::ControlEvent,
        seq: 7,
        timestamp_us: 77,
        stream_id: 2,
        payload: FramePayload::Control(event.clone()),
    };
    let payload = bincode::serialize(&frame).unwrap();
    let mut wire = Vec::new();
    wire.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    wire.extend_from_slice(&payload);
    let mut decoder = FrameDecoder::new();
    decoder.feed(&wire);
    assert_eq!(decoder.try_decode().unwrap(), Some(frame));
}
