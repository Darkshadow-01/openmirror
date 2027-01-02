use std::collections::BTreeMap;

use openmirror_core::crypto::keypair::KeyPair;
use openmirror_core::crypto::sas::WORDLIST;
use openmirror_core::error::ProtocolError;
use openmirror_core::notification::{
    decode_notification, encode_notification, NotificationPayload, NOTIFICATION_VERSION,
};
use openmirror_core::pairing::{
    decode_pairing_message, encode_pairing_message, PairingCompanion, PairingHost, PairingMessage,
    PairingPayload, Role, DEFAULT_PAIRING_TTL_SECS, MAX_PAIRING_TTL_SECS,
};
use openmirror_core::session::{
    decode_session_handshake, encode_session_handshake, EncryptedSession, SessionHandshakeMessage,
    SessionInitiator, SessionResponder,
};
use openmirror_core::trust::{Endpoint, InMemoryTrustStore, TrustStore, TrustedPeer};
use openmirror_core::video::{
    decode_video_capability, decode_video_feedback, decode_video_packet, encode_video_capability,
    encode_video_feedback, encode_video_packet, VideoCapability, VideoCapabilityType,
    VideoFeedback, VideoPacket, VideoPacketType, VIDEO_CAPABILITY_VERSION,
};
use openmirror_core::wire::{
    decode_control, encode_control, encode_frame, ControlEvent, Frame, FrameDecoder, FrameKind,
    KeyAction, KeyEvent, NavAction, ScrollEvent, TouchAction, TouchEvent, MAX_FRAME_SIZE,
};
use ring::digest;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("protocol-fixtures.json")).unwrap()
}

fn hex_encode(bytes: &[u8]) -> String {
    hex::encode(bytes)
}

fn hex_decode(value: &str) -> Vec<u8> {
    hex::decode(value).unwrap()
}

fn keypair(value: &Value) -> KeyPair {
    let bytes: [u8; 32] = hex_decode(value.as_str().unwrap()).try_into().unwrap();
    KeyPair::from_private_bytes(bytes)
}

fn transcript(domain: &[u8], parts: [&[u8]; 4]) -> String {
    let mut data = Vec::new();
    data.extend_from_slice(domain);
    for part in parts {
        data.extend_from_slice(part);
    }
    hex_encode(digest::digest(&digest::SHA256, &data).as_ref())
}

#[test]
fn fixture_constants_roles_directions_and_wordlist() {
    let v = fixture();
    assert_eq!(v["protocol_version"], 1);
    assert_eq!(v["max_frame_size"], MAX_FRAME_SIZE as u64);
    assert_eq!(v["default_pairing_ttl_secs"], DEFAULT_PAIRING_TTL_SECS);
    assert_eq!(v["max_pairing_ttl_secs"], MAX_PAIRING_TTL_SECS);
    assert_eq!(v["roles"]["host"], 0);
    assert_eq!(v["roles"]["companion"], 1);

    let words: Vec<&str> = v["sas_wordlist"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w.as_str().unwrap())
        .collect();
    assert_eq!(words, WORDLIST.to_vec());
}

#[test]
fn fixture_pairing_payload_and_deterministic_pairing_handshake() {
    let v = fixture();
    let pp = &v["pairing_payload"];
    let host_id = keypair(&pp["host_identity_private_hex"]);
    assert_eq!(
        hex_encode(host_id.public().as_bytes()),
        pp["host_public_key_hex"].as_str().unwrap()
    );
    let token: [u8; 16] = hex_decode(pp["token_hex"].as_str().unwrap())
        .try_into()
        .unwrap();
    let payload = PairingPayload::with_token(
        pp["address"].as_str().unwrap(),
        pp["port"].as_u64().unwrap() as u16,
        host_id.public(),
        token,
        pp["issued_at"].as_u64().unwrap(),
        pp["expires_at"].as_u64().unwrap() - pp["issued_at"].as_u64().unwrap(),
    )
    .unwrap();
    let json = payload.encode().unwrap();
    assert_eq!(json, pp["json"].as_str().unwrap());
    assert_eq!(PairingPayload::decode(&json).unwrap(), payload);

    let p = &v["pairing"];
    let companion_id = keypair(&p["companion_identity_private_hex"]);
    let host_eph = keypair(&p["host_ephemeral_private_hex"]);
    let companion_eph = keypair(&p["companion_ephemeral_private_hex"]);
    let host_eph_pub = host_eph.public();
    let companion_eph_pub = companion_eph.public();
    assert_eq!(
        hex_encode(host_eph.public().as_bytes()),
        p["host_ephemeral_public_key_hex"].as_str().unwrap()
    );
    assert_eq!(
        hex_encode(companion_eph.public().as_bytes()),
        p["companion_ephemeral_public_key_hex"].as_str().unwrap()
    );
    let now = p["now_unix"].as_u64().unwrap();

    let mut host =
        PairingHost::new_with_ephemeral(host_id.clone(), payload.clone(), host_eph).unwrap();
    let mut companion = PairingCompanion::new_with_ephemeral(
        companion_id.clone(),
        payload.clone(),
        now,
        companion_eph,
    )
    .unwrap();

    let hello = companion.hello();
    let hello_json =
        String::from_utf8(encode_pairing_message(&PairingMessage::Hello(hello.clone())).unwrap())
            .unwrap();
    assert_eq!(hello_json, p["hello_json"].as_str().unwrap());
    assert_eq!(
        hex_encode(hello.token_proof.as_ref().unwrap()),
        p["token_proof_companion_hex"].as_str().unwrap()
    );

    let decoded_hello =
        decode_pairing_message(p["hello_json"].as_str().unwrap().as_bytes()).unwrap();
    let PairingMessage::Hello(decoded_hello) = decoded_hello else {
        panic!("expected hello");
    };
    let response = host.handle_hello(&decoded_hello, now).unwrap();
    let response_json = String::from_utf8(
        encode_pairing_message(&PairingMessage::Response(response.clone())).unwrap(),
    )
    .unwrap();
    assert_eq!(response_json, p["response_json"].as_str().unwrap());
    assert_eq!(
        hex_encode(response.token_proof.as_ref().unwrap()),
        p["token_proof_host_hex"].as_str().unwrap()
    );
    companion.handle_response(&response).unwrap();

    assert_eq!(
        transcript(
            b"openmirror-v1-pairing-transcript",
            [
                host_id.public().as_bytes(),
                host_eph_pub.as_bytes(),
                companion_id.public().as_bytes(),
                companion_eph_pub.as_bytes(),
            ]
        ),
        p["transcript_hex"].as_str().unwrap()
    );
    assert_eq!(
        hex_encode(host.fingerprint().unwrap().as_bytes()),
        p["fingerprint_hex"].as_str().unwrap()
    );
    assert_eq!(host.sas().unwrap(), p["sas_words"].as_str().unwrap());
    assert_eq!(
        host.sas_digits().unwrap(),
        p["sas_digits"].as_str().unwrap()
    );
    assert_eq!(host.sas().unwrap(), companion.sas().unwrap());
    assert_eq!(host.sas_digits().unwrap(), companion.sas_digits().unwrap());
    assert!(host.trusted_peer().is_none());

    let companion_confirm = companion.confirm_sas().unwrap();
    assert_eq!(
        hex_encode(&companion_confirm.confirm_mac),
        p["confirm_mac_companion_hex"].as_str().unwrap()
    );
    let companion_confirm_json = String::from_utf8(
        encode_pairing_message(&PairingMessage::Confirm(companion_confirm.clone())).unwrap(),
    )
    .unwrap();
    assert_eq!(
        companion_confirm_json,
        p["confirm_companion_json"].as_str().unwrap()
    );
    host.handle_confirm(&companion_confirm).unwrap();
    assert!(host.trusted_peer().is_none());
    let host_confirm = host.confirm_sas().unwrap();
    assert_eq!(
        hex_encode(&host_confirm.confirm_mac),
        p["confirm_mac_host_hex"].as_str().unwrap()
    );
    let host_confirm_json = String::from_utf8(
        encode_pairing_message(&PairingMessage::Confirm(host_confirm.clone())).unwrap(),
    )
    .unwrap();
    assert_eq!(host_confirm_json, p["confirm_host_json"].as_str().unwrap());
    companion.handle_confirm(&host_confirm).unwrap();
    assert!(host.is_complete());
    assert!(companion.is_complete());

    let host_peer = host.trusted_peer().unwrap();
    let host_peer_fixture = &p["host_trusted_peer"];
    assert_eq!(
        hex_encode(host_peer.public_key.as_bytes()),
        host_peer_fixture["public_key_hex"].as_str().unwrap()
    );
    assert_eq!(host_peer.name, host_peer_fixture["name"].as_str().unwrap());
    assert_eq!(host_peer.endpoint, None);
    assert_eq!(
        host_peer.paired_at,
        host_peer_fixture["paired_at"].as_u64().unwrap()
    );

    let companion_peer = companion.trusted_peer().unwrap();
    let companion_peer_fixture = &p["companion_trusted_peer"];
    assert_eq!(
        hex_encode(companion_peer.public_key.as_bytes()),
        companion_peer_fixture["public_key_hex"].as_str().unwrap()
    );
    assert_eq!(
        companion_peer.endpoint,
        Some(Endpoint {
            address: companion_peer_fixture["endpoint"]["address"]
                .as_str()
                .unwrap()
                .into(),
            port: companion_peer_fixture["endpoint"]["port"].as_u64().unwrap() as u16,
        })
    );
    assert_eq!(
        companion_peer.paired_at,
        companion_peer_fixture["paired_at"].as_u64().unwrap()
    );

    let host_keys = host.session_keys().unwrap();
    let companion_keys = companion.session_keys().unwrap();
    assert_eq!(
        hex_encode(host_keys.companion_to_host.as_bytes()),
        p["d2s_key_hex"].as_str().unwrap()
    );
    assert_eq!(
        hex_encode(host_keys.host_to_companion.as_bytes()),
        p["s2d_key_hex"].as_str().unwrap()
    );
    assert_eq!(
        hex_encode(companion_keys.companion_to_host.as_bytes()),
        p["companion_d2s_key_hex"].as_str().unwrap()
    );
    assert_eq!(
        hex_encode(companion_keys.host_to_companion.as_bytes()),
        p["companion_s2d_key_hex"].as_str().unwrap()
    );
}

#[test]
fn fixture_pairing_rejects_tamper_expiry_and_failed_flows_pin_no_trust() {
    let v = fixture();
    let pp = &v["pairing_payload"];
    let p = &v["pairing"];
    let host_id = keypair(&pp["host_identity_private_hex"]);
    let companion_id = keypair(&p["companion_identity_private_hex"]);
    let payload = PairingPayload::decode(pp["json"].as_str().unwrap()).unwrap();
    let now = p["now_unix"].as_u64().unwrap();

    // Expired payloads are rejected before either side can trust the peer.
    assert!(matches!(
        PairingCompanion::new(companion_id.clone(), payload.clone(), payload.expires_at),
        Err(ProtocolError::PairingExpired)
    ));
    let mut host = PairingHost::new(host_id.clone(), payload.clone()).unwrap();
    let mut companion = PairingCompanion::new(companion_id.clone(), payload.clone(), now).unwrap();
    let hello = companion.hello();
    assert!(matches!(
        host.handle_hello(&hello, payload.expires_at),
        Err(ProtocolError::PairingExpired)
    ));
    assert!(host.trusted_peer().is_none());

    // Tampered token proof is rejected and pins nothing.
    let mut bad_hello = hello.clone();
    bad_hello.token_proof.as_mut().unwrap()[0] ^= 1;
    assert!(matches!(
        host.handle_hello(&bad_hello, now),
        Err(ProtocolError::InvalidTokenProof)
    ));
    let store = InMemoryTrustStore::new();
    assert!(store.list().is_empty());
    assert!(host.trusted_peer().is_none());
    assert!(companion.trusted_peer().is_none());

    // Tampered SAS confirm MAC is rejected; neither side completes or pins Trust.
    let response = host.handle_hello(&hello, now).unwrap();
    companion.handle_response(&response).unwrap();
    let confirm = companion.confirm_sas().unwrap();
    let mut bad_confirm = confirm.clone();
    bad_confirm.confirm_mac[0] ^= 1;
    assert!(matches!(
        host.handle_confirm(&bad_confirm),
        Err(ProtocolError::KeyConfirmationFailed)
    ));
    assert!(!host.is_complete());
    assert!(host.trusted_peer().is_none());
}

#[test]
fn fixture_device_name_is_bound_to_confirm_mac_in_pairing_and_reconnect() {
    let v = fixture();
    let pp = &v["pairing_payload"];
    let p = &v["pairing"];
    let s = &v["session"];
    let d = &v["device_name_binding"];
    let name = d["device_name"].as_str().unwrap();
    let host_id = keypair(&pp["host_identity_private_hex"]);
    let companion_id = keypair(&p["companion_identity_private_hex"]);
    let payload = PairingPayload::decode(pp["json"].as_str().unwrap()).unwrap();
    let now = p["now_unix"].as_u64().unwrap();

    let mut pairing_host = PairingHost::new_with_ephemeral(
        host_id.clone(),
        payload.clone(),
        keypair(&p["host_ephemeral_private_hex"]),
    )
    .unwrap();
    let mut pairing_companion = PairingCompanion::new_with_ephemeral(
        companion_id.clone(),
        payload.clone(),
        now,
        keypair(&p["companion_ephemeral_private_hex"]),
    )
    .unwrap()
    .with_device_name(name);
    let hello = pairing_companion.hello();
    assert_eq!(
        String::from_utf8(encode_pairing_message(&PairingMessage::Hello(hello.clone())).unwrap())
            .unwrap(),
        d["pairing_hello_json"].as_str().unwrap()
    );
    let response = pairing_host.handle_hello(&hello, now).unwrap();
    pairing_companion.handle_response(&response).unwrap();
    let companion_confirm = pairing_companion.confirm_sas().unwrap();
    assert_eq!(
        hex_encode(&companion_confirm.confirm_mac),
        d["pairing_confirm_mac_companion_hex"].as_str().unwrap()
    );
    pairing_host.handle_confirm(&companion_confirm).unwrap();
    let host_confirm = pairing_host.confirm_sas().unwrap();
    assert_eq!(
        hex_encode(&host_confirm.confirm_mac),
        d["pairing_confirm_mac_host_hex"].as_str().unwrap()
    );
    pairing_companion.handle_confirm(&host_confirm).unwrap();
    assert!(pairing_host.is_complete() && pairing_companion.is_complete());

    // Changing the name in transit fails confirm MAC verification.
    let mut tampered_companion = PairingCompanion::new_with_ephemeral(
        companion_id.clone(),
        payload.clone(),
        now,
        keypair(&p["companion_ephemeral_private_hex"]),
    )
    .unwrap()
    .with_device_name(name);
    let mut tampered_hello = tampered_companion.hello();
    tampered_hello.device_name = Some("Spoofed Phone".into());
    let mut tampered_host = PairingHost::new_with_ephemeral(
        host_id.clone(),
        payload,
        keypair(&p["host_ephemeral_private_hex"]),
    )
    .unwrap();
    let response = tampered_host.handle_hello(&tampered_hello, now).unwrap();
    tampered_companion.handle_response(&response).unwrap();
    assert!(matches!(
        tampered_host.handle_confirm(&tampered_companion.confirm_sas().unwrap()),
        Err(ProtocolError::KeyConfirmationFailed)
    ));
    assert!(!tampered_host.is_complete());
    assert!(tampered_host.trusted_peer().is_none());

    let mut host_store = InMemoryTrustStore::new();
    host_store
        .add(TrustedPeer {
            public_key: companion_id.public(),
            name: name.into(),
            endpoint: None,
            paired_at: now,
        })
        .unwrap();
    let mut initiator = SessionInitiator::new_with_ephemeral(
        companion_id.clone(),
        Role::Companion,
        host_id.public(),
        keypair(&s["companion_ephemeral_private_hex"]),
    )
    .with_device_name(name);
    let mut responder = SessionResponder::new_with_ephemeral(
        host_id.clone(),
        Role::Host,
        keypair(&s["host_ephemeral_private_hex"]),
    );
    let hello = initiator.hello();
    assert_eq!(
        String::from_utf8(
            encode_session_handshake(&SessionHandshakeMessage::Hello(hello.clone())).unwrap()
        )
        .unwrap(),
        d["session_hello_json"].as_str().unwrap()
    );
    let response = responder.handle_hello(&hello, &host_store).unwrap();
    initiator.handle_response(&response).unwrap();
    let companion_confirm = initiator.confirm().unwrap();
    assert_eq!(
        hex_encode(&companion_confirm.key_confirmation),
        d["session_confirm_mac_companion_hex"].as_str().unwrap()
    );
    responder.handle_confirm(&companion_confirm).unwrap();
    let host_confirm = responder.confirm().unwrap();
    assert_eq!(
        hex_encode(&host_confirm.key_confirmation),
        d["session_confirm_mac_host_hex"].as_str().unwrap()
    );
    initiator.handle_confirm(&host_confirm).unwrap();
    assert!(initiator.is_complete() && responder.is_complete());

    let mut tampered_initiator =
        SessionInitiator::new(companion_id, Role::Companion, host_id.public())
            .with_device_name(name);
    let mut tampered_hello = tampered_initiator.hello();
    tampered_hello.device_name = Some("Spoofed Phone".into());
    let mut tampered_responder = SessionResponder::new(host_id, Role::Host);
    let response = tampered_responder
        .handle_hello(&tampered_hello, &host_store)
        .unwrap();
    tampered_initiator.handle_response(&response).unwrap();
    let confirm = tampered_initiator.confirm().unwrap();
    let _host_confirm = tampered_responder.confirm().unwrap();
    assert!(matches!(
        tampered_responder.handle_confirm(&confirm),
        Err(ProtocolError::KeyConfirmationFailed)
    ));
    assert!(!tampered_responder.is_complete());
}

#[test]
fn fixture_deterministic_session_reconnect_and_encrypted_envelopes() {
    let v = fixture();
    let p = &v["pairing"];
    let s = &v["session"];
    let host_id = keypair(&p["host_identity_private_hex"]);
    let companion_id = keypair(&p["companion_identity_private_hex"]);
    let host_sess_eph = keypair(&s["host_ephemeral_private_hex"]);
    let companion_sess_eph = keypair(&s["companion_ephemeral_private_hex"]);
    let host_sess_pub = host_sess_eph.public();
    let companion_sess_pub = companion_sess_eph.public();
    assert_eq!(
        hex_encode(host_sess_pub.as_bytes()),
        s["host_ephemeral_public_key_hex"].as_str().unwrap()
    );
    assert_eq!(
        hex_encode(companion_sess_pub.as_bytes()),
        s["companion_ephemeral_public_key_hex"].as_str().unwrap()
    );

    let mut host_store = InMemoryTrustStore::new();
    host_store
        .add(TrustedPeer {
            public_key: companion_id.public(),
            name: String::new(),
            endpoint: None,
            paired_at: p["now_unix"].as_u64().unwrap(),
        })
        .unwrap();

    let mut initiator = SessionInitiator::new_with_ephemeral(
        companion_id.clone(),
        Role::Companion,
        host_id.public(),
        companion_sess_eph,
    );
    let mut responder =
        SessionResponder::new_with_ephemeral(host_id.clone(), Role::Host, host_sess_eph);
    let hello = initiator.hello();
    let hello_json = String::from_utf8(
        encode_session_handshake(&SessionHandshakeMessage::Hello(hello.clone())).unwrap(),
    )
    .unwrap();
    assert_eq!(hello_json, s["hello_json"].as_str().unwrap());
    let decoded = decode_session_handshake(hello_json.as_bytes()).unwrap();
    let SessionHandshakeMessage::Hello(decoded_hello) = decoded else {
        panic!("expected hello");
    };
    let response = responder.handle_hello(&decoded_hello, &host_store).unwrap();
    let response_json = String::from_utf8(
        encode_session_handshake(&SessionHandshakeMessage::Response(response.clone())).unwrap(),
    )
    .unwrap();
    assert_eq!(response_json, s["response_json"].as_str().unwrap());
    initiator.handle_response(&response).unwrap();

    assert_eq!(
        transcript(
            b"openmirror-v1-session-transcript",
            [
                host_id.public().as_bytes(),
                host_sess_pub.as_bytes(),
                companion_id.public().as_bytes(),
                companion_sess_pub.as_bytes(),
            ]
        ),
        s["transcript_hex"].as_str().unwrap()
    );

    let initiator_confirm = initiator.confirm().unwrap();
    let responder_confirm = responder.confirm().unwrap();
    assert_eq!(
        hex_encode(&initiator_confirm.key_confirmation),
        s["confirm_mac_companion_hex"].as_str().unwrap()
    );
    assert_eq!(
        hex_encode(&responder_confirm.key_confirmation),
        s["confirm_mac_host_hex"].as_str().unwrap()
    );
    let initiator_confirm_json = String::from_utf8(
        encode_session_handshake(&SessionHandshakeMessage::Confirm(initiator_confirm.clone()))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        initiator_confirm_json,
        s["confirm_companion_json"].as_str().unwrap()
    );
    let responder_confirm_json = String::from_utf8(
        encode_session_handshake(&SessionHandshakeMessage::Confirm(responder_confirm.clone()))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        responder_confirm_json,
        s["confirm_host_json"].as_str().unwrap()
    );
    responder.handle_confirm(&initiator_confirm).unwrap();
    initiator.handle_confirm(&responder_confirm).unwrap();
    assert!(initiator.is_complete());
    assert!(responder.is_complete());

    let host_keys = responder.session_keys().unwrap();
    let companion_keys = initiator.session_keys().unwrap();
    assert_eq!(
        hex_encode(host_keys.companion_to_host.as_bytes()),
        s["d2s_key_hex"].as_str().unwrap()
    );
    assert_eq!(
        hex_encode(host_keys.host_to_companion.as_bytes()),
        s["s2d_key_hex"].as_str().unwrap()
    );
    assert_eq!(
        hex_encode(companion_keys.companion_to_host.as_bytes()),
        s["companion_d2s_key_hex"].as_str().unwrap()
    );
    assert_eq!(
        hex_encode(companion_keys.host_to_companion.as_bytes()),
        s["companion_s2d_key_hex"].as_str().unwrap()
    );

    // Re-encrypt the exact envelope fixture entries from the deterministic session keys.
    let mut host_session = EncryptedSession::new(host_keys.clone(), Role::Host);
    let mut companion_session = EncryptedSession::new(companion_keys.clone(), Role::Companion);
    let envelopes: Vec<&Value> = v["encrypted_frames"].as_array().unwrap().iter().collect();
    let expected_control = ControlEvent::Touch(TouchEvent {
        pointer_id: 0,
        action: TouchAction::Down,
        x: 0.5,
        y: 0.25,
    });
    let control_payload = encode_control(&expected_control).unwrap();
    let sealed_control = host_session
        .seal(&Frame {
            kind: FrameKind::Control,
            payload: control_payload,
        })
        .unwrap();
    assert_eq!(
        hex_encode(&sealed_control.payload),
        envelopes[0]["envelope_hex"].as_str().unwrap()
    );
    assert_eq!(envelopes[0]["seq"], 1);

    let sealed_heartbeat = companion_session
        .seal(&Frame {
            kind: FrameKind::Heartbeat,
            payload: hex_decode(envelopes[1]["plaintext_hex"].as_str().unwrap()),
        })
        .unwrap();
    assert_eq!(
        hex_encode(&sealed_heartbeat.payload),
        envelopes[1]["envelope_hex"].as_str().unwrap()
    );
    let sealed_second = host_session
        .seal(&Frame {
            kind: FrameKind::Heartbeat,
            payload: hex_decode(envelopes[2]["plaintext_hex"].as_str().unwrap()),
        })
        .unwrap();
    assert_eq!(
        hex_encode(&sealed_second.payload),
        envelopes[2]["envelope_hex"].as_str().unwrap()
    );
    assert_eq!(
        host_session.open(&sealed_heartbeat).unwrap().payload,
        hex_decode(envelopes[1]["plaintext_hex"].as_str().unwrap())
    );
    assert_eq!(
        companion_session.open(&sealed_control).unwrap().payload,
        encode_control(&expected_control).unwrap()
    );

    // Envelopes never carry their plaintext payload verbatim.
    for (sealed, entry) in [&sealed_control, &sealed_heartbeat, &sealed_second]
        .into_iter()
        .zip(envelopes.iter())
    {
        let plaintext = hex_decode(entry["plaintext_hex"].as_str().unwrap());
        assert!(
            !sealed
                .payload
                .windows(plaintext.len())
                .any(|window| window == plaintext.as_slice()),
            "plaintext leaked into encrypted envelope {}",
            entry["name"].as_str().unwrap()
        );
    }

    // Replay, rollback, tamper, wrong kind, and wrong direction are rejected.
    // Tampered ciphertext must not advance the replay guard before the genuine frame.
    assert!(matches!(
        companion_session.open(&sealed_control),
        Err(ProtocolError::ReplayDetected)
    ));
    let mut tampered_second = sealed_second.clone();
    tampered_second.payload[8] ^= 1;
    assert!(companion_session.open(&tampered_second).is_err());
    assert_eq!(
        companion_session.open(&sealed_second).unwrap().payload,
        hex_decode(envelopes[2]["plaintext_hex"].as_str().unwrap())
    );
    assert!(companion_session.open(&sealed_second).is_err());
    assert!(companion_session.open(&sealed_control).is_err());

    let mut fresh_companion = EncryptedSession::new(companion_keys.clone(), Role::Companion);
    let mut tampered = sealed_control.clone();
    tampered.payload[10] ^= 0x01;
    assert!(fresh_companion.open(&tampered).is_err());
    let mut wrong_kind = sealed_control.clone();
    wrong_kind.kind = FrameKind::Video;
    assert!(fresh_companion.open(&wrong_kind).is_err());
    assert!(fresh_companion.open(&sealed_heartbeat).is_err());

    let mut fresh_host = EncryptedSession::new(host_keys.clone(), Role::Host);
    assert!(fresh_host.open(&sealed_control).is_err());

    // A validly encrypted seq=0 envelope is rejected even on a fresh session.
    for rejection in v["encrypted_frame_rejections"].as_array().unwrap() {
        let plaintext = hex_decode(rejection["plaintext_hex"].as_str().unwrap());
        let envelope = hex_decode(rejection["envelope_hex"].as_str().unwrap());
        assert!(
            !envelope
                .windows(plaintext.len())
                .any(|window| window == plaintext.as_slice()),
            "plaintext leaked into rejected envelope {}",
            rejection["name"].as_str().unwrap()
        );
        let frame = Frame {
            kind: FrameKind::try_from(rejection["kind"].as_u64().unwrap() as u8).unwrap(),
            payload: envelope,
        };
        let result = match rejection["direction"].as_str().unwrap() {
            "host_to_companion" => {
                EncryptedSession::new(companion_keys.clone(), Role::Companion).open(&frame)
            }
            "companion_to_host" => {
                EncryptedSession::new(host_keys.clone(), Role::Host).open(&frame)
            }
            other => panic!("unknown fixture direction: {other}"),
        };
        assert!(
            result.is_err(),
            "expected rejection for {}",
            rejection["name"].as_str().unwrap()
        );
    }
}

#[test]
fn fixture_video_packets_and_capability_match_kotlin() {
    let v = fixture();
    let video = &v["video"];
    assert_eq!(video["capability_version"], VIDEO_CAPABILITY_VERSION as u64);
    let capability_bytes = video["capability_json"].as_str().unwrap().as_bytes();
    assert_eq!(
        String::from_utf8(encode_video_capability(&VideoCapability::host_h264_v1()).unwrap())
            .unwrap(),
        video["capability_json"].as_str().unwrap()
    );
    let decoded_capability = decode_video_capability(capability_bytes).unwrap();
    assert_eq!(
        decoded_capability,
        VideoCapability {
            message_type: VideoCapabilityType::VideoCapability,
            version: VIDEO_CAPABILITY_VERSION,
            codecs: vec!["h264".into()],
            profiles: vec!["baseline".into(), "main".into()],
        }
    );
    assert!(decoded_capability.supports_h264());
    assert_eq!(FrameKind::try_from(0x07).unwrap(), FrameKind::Capability);
    assert_eq!(FrameKind::try_from(0x08).unwrap(), FrameKind::VideoFeedback);
    assert_eq!(FrameKind::try_from(0x09).unwrap(), FrameKind::TrustRevoke);
    assert_eq!(
        openmirror_core::wire::encode_trust_revoke(),
        vec![openmirror_core::wire::TRUST_REVOKE_VERSION]
    );
    openmirror_core::wire::decode_trust_revoke(&[openmirror_core::wire::TRUST_REVOKE_VERSION])
        .unwrap();
    assert!(
        openmirror_core::wire::decode_trust_revoke(&[2]).is_err(),
        "unsupported revoke version must be rejected"
    );

    let feedback_entry = &video["feedback_packet"];
    let feedback = VideoFeedback {
        pressure: feedback_entry["pressure"].as_bool().unwrap(),
        dropped_frames: feedback_entry["dropped_frames"].as_u64().unwrap() as u32,
        decode_errors: feedback_entry["decode_errors"].as_u64().unwrap() as u32,
    };
    let feedback_hex = feedback_entry["packet_hex"].as_str().unwrap();
    assert_eq!(hex_encode(&encode_video_feedback(&feedback)), feedback_hex);
    assert_eq!(
        decode_video_feedback(&hex_decode(feedback_hex)).unwrap(),
        feedback
    );
    assert_eq!(feedback_entry["version"].as_u64().unwrap(), 1);
    assert_eq!(feedback_entry["reserved"].as_u64().unwrap(), 0);

    for entry in [
        &video["config_packet"],
        &video["keyframe_packet"],
        &video["delta_packet"],
    ] {
        let packet_type = match entry["type"].as_u64().unwrap() as u8 {
            1 => VideoPacketType::Config,
            2 => VideoPacketType::Frame,
            other => panic!("unexpected packet type {other}"),
        };
        let packet = VideoPacket {
            packet_type,
            keyframe: entry["keyframe"].as_bool().unwrap(),
            rotation_quarter_turns: entry["rotation"].as_u64().unwrap() as u8,
            width: entry["width"].as_u64().unwrap() as u16,
            height: entry["height"].as_u64().unwrap() as u16,
            sequence: entry["sequence"].as_u64().unwrap() as u32,
            timestamp_us: entry["timestamp_us"].as_u64().unwrap(),
            data: hex_decode(entry["data_hex"].as_str().unwrap()),
        };
        let encoded = encode_video_packet(&packet).unwrap();
        assert_eq!(hex_encode(&encoded), entry["packet_hex"].as_str().unwrap());
        assert_eq!(
            decode_video_packet(&hex_decode(entry["packet_hex"].as_str().unwrap())).unwrap(),
            packet
        );
    }
}

#[test]
fn fixture_notifications_match_rust_and_reject_malformed_or_unknown_versions() {
    let v = fixture();
    let notifications = &v["notifications"];
    assert_eq!(notifications["version"], NOTIFICATION_VERSION as u64);
    assert_eq!(FrameKind::try_from(0x0A).unwrap(), FrameKind::Notification);

    let valid = &notifications["valid"];
    let expected = NotificationPayload {
        version: NOTIFICATION_VERSION,
        app_label: valid["app_label"].as_str().unwrap().to_string(),
        title: valid["title"].as_str().unwrap().to_string(),
        text: valid["text"].as_str().unwrap().to_string(),
    };
    let payload_hex = valid["payload_hex"].as_str().unwrap();
    let payload_bytes = encode_notification(&expected).unwrap();
    assert_eq!(hex_encode(&payload_bytes), payload_hex);
    assert_eq!(
        String::from_utf8(payload_bytes.clone()).unwrap(),
        valid["json"].as_str().unwrap()
    );
    assert_eq!(
        decode_notification(&hex_decode(payload_hex)).unwrap(),
        expected
    );

    for rejection in notifications["malformed"].as_array().unwrap() {
        let bytes = hex_decode(rejection["payload_hex"].as_str().unwrap());
        assert!(
            matches!(
                decode_notification(&bytes),
                Err(ProtocolError::MalformedFrame(_))
            ),
            "malformed notification {} must be rejected",
            rejection["name"].as_str().unwrap()
        );
    }
    for rejection in notifications["unsupported_versions"].as_array().unwrap() {
        let version = rejection["version"].as_u64().unwrap() as u8;
        let bytes = hex_decode(rejection["payload_hex"].as_str().unwrap());
        assert!(
            matches!(
                decode_notification(&bytes),
                Err(ProtocolError::UnsupportedVersion(actual)) if actual == version
            ),
            "notification version {version} must be rejected"
        );
    }
}

#[test]
fn fixture_frames_and_control_payloads_match_bincode() {
    let v = fixture();
    for entry in v["frames"].as_array().unwrap() {
        let kind_code = entry["kind"].as_u64().unwrap() as u8;
        let kind = FrameKind::try_from(kind_code).unwrap();
        let payload = hex_decode(entry["payload_hex"].as_str().unwrap());
        let frame = Frame { kind, payload };
        assert_eq!(
            hex_encode(&encode_frame(&frame).unwrap()),
            entry["frame_hex"].as_str().unwrap()
        );
        let bytes = hex_decode(entry["frame_hex"].as_str().unwrap());
        let mut decoder = FrameDecoder::new();
        decoder.feed(&bytes);
        assert_eq!(decoder.try_decode().unwrap(), Some(frame));
        assert_eq!(decoder.try_decode().unwrap(), None);
    }

    let controls: BTreeMap<&str, ControlEvent> = BTreeMap::from([
        (
            "touch_down",
            ControlEvent::Touch(TouchEvent {
                pointer_id: 0,
                action: TouchAction::Down,
                x: 0.5,
                y: 0.25,
            }),
        ),
        (
            "touch_up",
            ControlEvent::Touch(TouchEvent {
                pointer_id: 7,
                action: TouchAction::Up,
                x: 0.0,
                y: 1.0,
            }),
        ),
        (
            "touch_move",
            ControlEvent::Touch(TouchEvent {
                pointer_id: 2,
                action: TouchAction::Move,
                x: 0.125,
                y: 0.75,
            }),
        ),
        (
            "touch_cancel",
            ControlEvent::Touch(TouchEvent {
                pointer_id: -1,
                action: TouchAction::Cancel,
                x: 0.25,
                y: 0.5,
            }),
        ),
        (
            "key_down_none",
            ControlEvent::Key(KeyEvent {
                keycode: 66,
                action: KeyAction::Down,
                character: None,
                modifiers: 0,
            }),
        ),
        (
            "key_up_char_ascii",
            ControlEvent::Key(KeyEvent {
                keycode: 29,
                action: KeyAction::Up,
                character: Some('A'),
                modifiers: 1,
            }),
        ),
        (
            "key_down_char_eacute",
            ControlEvent::Key(KeyEvent {
                keycode: 31,
                action: KeyAction::Down,
                character: Some('é'),
                modifiers: 0,
            }),
        ),
        (
            "key_down_char_emoji",
            ControlEvent::Key(KeyEvent {
                keycode: 32,
                action: KeyAction::Down,
                character: Some('😀'),
                modifiers: 2,
            }),
        ),
        (
            "scroll",
            ControlEvent::Scroll(ScrollEvent {
                x: 0.25,
                y: 0.5,
                dx: -0.75,
                dy: 1.0,
            }),
        ),
        ("nav_home", ControlEvent::Nav(NavAction::Home)),
        ("nav_back", ControlEvent::Nav(NavAction::Back)),
        ("nav_recents", ControlEvent::Nav(NavAction::Recents)),
        (
            "nav_notifications",
            ControlEvent::Nav(NavAction::Notifications),
        ),
        (
            "nav_quick_settings",
            ControlEvent::Nav(NavAction::QuickSettings),
        ),
        ("nav_lock", ControlEvent::Nav(NavAction::Lock)),
        ("rotate_270", ControlEvent::Rotate(270)),
        ("volume_up", ControlEvent::VolumeUp),
        ("volume_down", ControlEvent::VolumeDown),
    ]);
    let fixture_controls = v["control_events"].as_array().unwrap();
    assert_eq!(fixture_controls.len(), controls.len());
    for entry in fixture_controls {
        let name = entry["name"].as_str().unwrap();
        let expected = controls.get(name).unwrap();
        let payload_hex = entry["payload_hex"].as_str().unwrap();
        let encoded = encode_control(expected).unwrap();
        assert_eq!(hex_encode(&encoded), payload_hex, "control {name}");
        assert_eq!(
            decode_control(&encoded).unwrap(),
            *expected,
            "control {name}"
        );
    }
}
