use openmirror_core::crypto::keypair::{KeyPair, PublicKey};
use openmirror_core::error::ProtocolError;
use openmirror_core::pairing::Role;
use openmirror_core::pairing::{
    decode_pairing_message, encode_pairing_message, PairingCompanion, PairingHello, PairingHost,
    PairingMessage, PairingPayload, PairingResponse, DEFAULT_PAIRING_TTL_SECS,
    MAX_PAIRING_TTL_SECS,
};
use openmirror_core::session::{
    decode_session_handshake, encode_session_handshake, EncryptedSession, SessionHandshakeMessage,
    SessionHello, SessionInitiator, SessionResponder, SessionResponse, SessionState,
    SessionStateMachine,
};
use openmirror_core::trust::{
    Endpoint, FileTrustStore, InMemoryTrustStore, TrustStore, TrustedPeer,
};
use openmirror_core::wire::{
    encode_control, encode_frame, ControlEvent, Frame, FrameDecoder, FrameKind, NavAction,
};

#[test]
fn pairing_payload_json_round_trip_and_expiry() {
    let host_key = KeyPair::generate().public();
    let issued = 1_700_000_000;
    let payload = PairingPayload::generate("192.168.1.20", 47654, host_key, issued).unwrap();

    assert_eq!(payload.version, 1);
    assert_eq!(payload.expires_at, issued + DEFAULT_PAIRING_TTL_SECS);
    assert!(!payload.is_expired(issued));
    assert!(!payload.is_expired(payload.expires_at - 1));
    assert!(payload.is_expired(payload.expires_at));

    let json = payload.encode().unwrap();
    for field in [
        "\"version\":1",
        "\"address\":\"192.168.1.20\"",
        "\"port\":47654",
        "\"token\":",
        "\"issued_at\":1700000000",
        "\"expires_at\":",
        "\"host_public_key\":",
    ] {
        assert!(json.contains(field), "missing {field} in {json}");
    }

    let decoded = PairingPayload::decode(&json).unwrap();
    assert_eq!(decoded, payload);
    assert!(decoded.validate(issued).is_ok());
    assert!(matches!(
        decoded.validate(payload.expires_at),
        Err(ProtocolError::PairingExpired)
    ));

    assert!(matches!(
        PairingPayload::with_token(
            "192.168.1.20",
            47654,
            host_key,
            [1u8; 16],
            issued,
            MAX_PAIRING_TTL_SECS + 1
        ),
        Err(ProtocolError::InvalidPayload(_))
    ));
    assert!(PairingPayload::decode("{not json}").is_err());
}

#[test]
fn expired_pairing_and_bad_token_leave_no_trust() {
    let host_id = KeyPair::generate();
    let companion_id = KeyPair::generate();
    let host_pub = host_id.public();
    let issued = 1_000;

    let payload = PairingPayload::generate("127.0.0.1", 9000, host_pub, issued).unwrap();
    let mut host = PairingHost::new(host_id.clone(), payload.clone()).unwrap();

    // Token mismatch: a companion that scanned a different QR token.
    let other_payload = PairingPayload::generate("127.0.0.1", 9000, host_pub, issued).unwrap();
    let wrong = PairingCompanion::new(companion_id.clone(), other_payload.clone(), issued).unwrap();
    let wrong_hello = wrong.hello();
    assert!(matches!(
        host.handle_hello(&wrong_hello, issued),
        Err(ProtocolError::InvalidTokenProof)
    ));

    // Expired payload is rejected by both sides and produces no Trust.
    let late = payload.expires_at + 1;
    assert!(matches!(
        host.handle_hello(&wrong_hello, late),
        Err(ProtocolError::PairingExpired)
    ));
    assert!(matches!(
        PairingCompanion::new(companion_id.clone(), payload.clone(), late),
        Err(ProtocolError::PairingExpired)
    ));
    let host_store = InMemoryTrustStore::new();
    assert!(host_store.list().is_empty());
    assert!(host.trusted_peer().is_none());
}

#[test]
fn loopback_pair_encrypt_tamper_replay_and_reconnect() {
    let now = 1_700_000_000;
    let host_id = KeyPair::generate();
    let companion_id = KeyPair::generate();
    let host_pub = host_id.public();
    let companion_pub = companion_id.public();

    let payload = PairingPayload::generate("127.0.0.1", 9000, host_pub, now).unwrap();
    let mut host = PairingHost::new(host_id.clone(), payload.clone()).unwrap();
    let mut companion =
        PairingCompanion::new(companion_id.clone(), payload.clone(), now + 1).unwrap();

    // Companion scans QR -> PairingHello travels as a Pairing frame.
    let hello = companion.hello();
    let hello_frame = Frame {
        kind: FrameKind::Pairing,
        payload: encode_pairing_message(&PairingMessage::Hello(hello.clone())).unwrap(),
    };
    let encoded = encode_frame(&hello_frame).unwrap();
    let mut decoder = FrameDecoder::new();
    decoder.feed(&encoded);
    let decoded = decoder.try_decode().unwrap().unwrap();
    let PairingMessage::Hello(wire_hello) = decode_pairing_message(&decoded.payload).unwrap()
    else {
        panic!("expected hello");
    };
    assert_eq!(wire_hello, hello);

    // Host verifies token + hello, responds.
    let response = host.handle_hello(&wire_hello, now + 1).unwrap();
    let response_bytes =
        encode_pairing_message(&PairingMessage::Response(response.clone())).unwrap();
    let PairingMessage::Response(wire_response) = decode_pairing_message(&response_bytes).unwrap()
    else {
        panic!("expected response");
    };
    assert_eq!(wire_response, response);

    companion.handle_response(&wire_response).unwrap();

    // Same SAS and fingerprint on both sides; no Trust before explicit confirm.
    assert_eq!(host.sas().unwrap(), companion.sas().unwrap());
    let digits = host.sas_digits().unwrap();
    assert_eq!(digits, companion.sas_digits().unwrap());
    assert_eq!(digits.len(), 6);
    assert!(digits.bytes().all(|b| b.is_ascii_digit()));
    assert_eq!(
        host.fingerprint().unwrap(),
        companion.fingerprint().unwrap()
    );
    assert!(host.trusted_peer().is_none());
    assert!(companion.trusted_peer().is_none());
    assert!(host.session_keys().is_err());

    // Companion confirms first; Host still cannot pin until it also confirms.
    let companion_confirm = companion.confirm_sas().unwrap();
    host.handle_confirm(&companion_confirm).unwrap();
    assert!(host.trusted_peer().is_none());
    let host_confirm = host.confirm_sas().unwrap();
    companion.handle_confirm(&host_confirm).unwrap();

    assert!(host.is_complete());
    assert!(companion.is_complete());
    let host_trust = host.trusted_peer().unwrap();
    let companion_trust = companion.trusted_peer().unwrap();
    assert_eq!(host_trust.public_key, companion_pub);
    assert_eq!(companion_trust.public_key, host_pub);
    assert_eq!(
        companion_trust.endpoint,
        Some(Endpoint {
            address: "127.0.0.1".into(),
            port: 9000
        })
    );

    let mut host_store = InMemoryTrustStore::new();
    host_store.add(host_trust).unwrap();
    let mut companion_store = InMemoryTrustStore::new();
    companion_store.add(companion_trust).unwrap();
    assert_eq!(host_store.list().len(), 1);
    assert_eq!(companion_store.list().len(), 1);

    // Encrypted session immediately after pairing.
    let mut host_session = EncryptedSession::new(host.session_keys().unwrap(), Role::Host);
    let mut companion_session =
        EncryptedSession::new(companion.session_keys().unwrap(), Role::Companion);

    let video = Frame {
        kind: FrameKind::Video,
        payload: vec![1, 2, 3, 4, 5, 6, 7, 8],
    };
    let sealed_video = host_session.seal(&video).unwrap();
    assert_eq!(sealed_video.kind, FrameKind::Video);
    assert_ne!(sealed_video.payload, video.payload);
    assert!(
        !sealed_video
            .payload
            .windows(video.payload.len())
            .any(|window| window == video.payload.as_slice()),
        "video plaintext must not appear in encrypted envelope"
    );
    assert_eq!(companion_session.open(&sealed_video).unwrap(), video);

    let control = Frame {
        kind: FrameKind::Control,
        payload: encode_control(&ControlEvent::Nav(NavAction::Home)).unwrap(),
    };
    let sealed_control = companion_session.seal(&control).unwrap();
    assert!(
        !sealed_control
            .payload
            .windows(control.payload.len())
            .any(|window| window == control.payload.as_slice()),
        "control plaintext must not appear in encrypted envelope"
    );
    assert_eq!(host_session.open(&sealed_control).unwrap(), control);

    // Tampering ciphertext, tag, sequence, or outer frame kind is rejected.
    let fresh = host_session
        .seal(&Frame {
            kind: FrameKind::Heartbeat,
            payload: vec![9, 9, 9],
        })
        .unwrap();

    let mut bad_tag = fresh.clone();
    let last = bad_tag.payload.len() - 1;
    bad_tag.payload[last] ^= 0x01;
    assert!(companion_session.open(&bad_tag).is_err());

    let mut bad_kind = fresh.clone();
    bad_kind.kind = FrameKind::Control;
    assert!(companion_session.open(&bad_kind).is_err());

    let mut bad_seq = fresh.clone();
    bad_seq.payload[0] ^= 0x01;
    assert!(companion_session.open(&bad_seq).is_err());

    // The untouched frame still decrypts; replaying it (or rolling back) fails.
    let opened = companion_session.open(&fresh).unwrap();
    assert_eq!(opened.payload, vec![9, 9, 9]);
    assert!(matches!(
        companion_session.open(&fresh),
        Err(ProtocolError::ReplayDetected)
    ));
    assert!(matches!(
        companion_session.open(&sealed_video),
        Err(ProtocolError::ReplayDetected)
    ));

    // Wrong local role uses the wrong directional key.
    let mut wrong_side = EncryptedSession::new(host.session_keys().unwrap(), Role::Host);
    assert!(wrong_side.open(&sealed_video).is_err());

    // Clean disconnect: state machine clears control gating while Trust remains.
    let mut state = SessionStateMachine::new();
    assert_eq!(state.state(), SessionState::Disconnected);
    assert!(!state.can_send_control());
    state.begin_connect(host_pub, &companion_store).unwrap();
    assert_eq!(state.state(), SessionState::Connecting);
    state.connected().unwrap();
    assert_eq!(state.state(), SessionState::Connected);
    assert!(state.can_send_control());
    state.connection_lost();
    assert_eq!(state.state(), SessionState::Reconnecting);
    assert!(!state.can_send_control());
    state.begin_connect(host_pub, &companion_store).unwrap();
    state.connected().unwrap();

    // Reconnect: no QR/token; pinned identity keys authenticate fresh ephemeral keys.
    let mut initiator = SessionInitiator::new(companion_id.clone(), Role::Companion, host_pub);
    let mut responder = SessionResponder::new(host_id.clone(), Role::Host);
    let session_hello = initiator.hello();
    let hello_bytes =
        encode_session_handshake(&SessionHandshakeMessage::Hello(session_hello.clone())).unwrap();
    let SessionHandshakeMessage::Hello(session_hello) =
        decode_session_handshake(&hello_bytes).unwrap()
    else {
        panic!("expected session hello");
    };
    let session_response = responder.handle_hello(&session_hello, &host_store).unwrap();
    initiator.handle_response(&session_response).unwrap();
    let initiator_confirm = initiator.confirm().unwrap();
    let responder_confirm = responder.confirm().unwrap();
    responder.handle_confirm(&initiator_confirm).unwrap();
    initiator.handle_confirm(&responder_confirm).unwrap();
    assert!(initiator.is_complete());
    assert!(responder.is_complete());
    assert_eq!(responder.peer().unwrap().public_key, companion_pub);

    // Fresh session keys: old-session ciphertext does not open under them.
    let mut host_session2 = EncryptedSession::new(responder.session_keys().unwrap(), Role::Host);
    let mut companion_session2 =
        EncryptedSession::new(initiator.session_keys().unwrap(), Role::Companion);
    assert!(companion_session2.open(&fresh).is_err());
    let ping = Frame {
        kind: FrameKind::Heartbeat,
        payload: vec![0xAB, 0xCD],
    };
    let sealed = host_session2.seal(&ping).unwrap();
    assert_eq!(companion_session2.open(&sealed).unwrap(), ping);

    // Untrusted identity is rejected by the responder.
    let outsider_id = KeyPair::generate();
    let outsider = SessionInitiator::new(outsider_id, Role::Companion, host_pub);
    let mut responder2 = SessionResponder::new(host_id.clone(), Role::Host);
    assert!(matches!(
        responder2.handle_hello(&outsider.hello(), &host_store),
        Err(ProtocolError::UntrustedPeer)
    ));

    // Forgetting the pinned companion revokes reconnect.
    assert!(host_store.remove(&companion_pub).unwrap());
    let mut responder3 = SessionResponder::new(host_id, Role::Host);
    assert!(matches!(
        responder3.handle_hello(&session_hello, &host_store),
        Err(ProtocolError::UntrustedPeer)
    ));
    assert!(!host_store.remove(&companion_pub).unwrap());
}

#[test]
fn handshakes_reject_low_order_x25519_peer_keys() {
    let low_order = PublicKey::from_slice(&[0u8; 32]).unwrap();
    let host_id = KeyPair::generate();
    let host_pub = host_id.public();
    let companion_id = KeyPair::generate();
    let companion_pub = companion_id.public();

    // USB pairing Host rejects a low-order ephemeral key in a tokenless Hello.
    let mut host = PairingHost::new_usb(host_id.clone()).unwrap();
    let hello = PairingHello {
        version: 1,
        role: Role::Companion,
        identity_public_key: companion_pub,
        ephemeral_public_key: low_order,
        token_proof: None,
        device_name: None,
    };
    assert!(host.handle_hello(&hello, 1_000).is_err());

    // USB pairing Companion rejects a low-order ephemeral key in Response.
    let mut companion = PairingCompanion::new_usb(companion_id.clone(), 1_000).unwrap();
    let response = PairingResponse {
        version: 1,
        role: Role::Host,
        identity_public_key: host_pub,
        ephemeral_public_key: low_order,
        token_proof: None,
    };
    assert!(companion.handle_response(&response).is_err());

    // Reconnect Responder rejects a low-order ephemeral key from a trusted peer.
    let mut store = InMemoryTrustStore::new();
    store
        .add(TrustedPeer {
            public_key: companion_pub,
            name: String::new(),
            endpoint: None,
            paired_at: 1,
        })
        .unwrap();
    let mut responder = SessionResponder::new(host_id, Role::Host);
    let hello = SessionHello {
        version: 1,
        role: Role::Companion,
        identity_public_key: companion_pub,
        ephemeral_public_key: low_order,
        device_name: None,
    };
    assert!(responder.handle_hello(&hello, &store).is_err());

    // Reconnect Initiator rejects a low-order ephemeral key in Response.
    let mut initiator = SessionInitiator::new(companion_id, Role::Companion, host_pub);
    let response = SessionResponse {
        version: 1,
        role: Role::Host,
        identity_public_key: host_pub,
        ephemeral_public_key: low_order,
    };
    assert!(initiator.handle_response(&response).is_err());
}

#[test]
fn trust_store_file_persists_and_forgets() {
    let dir = std::env::temp_dir().join(format!(
        "openmirror-trust-test-{}-{}",
        std::process::id(),
        rand::random::<u64>()
    ));
    let path = dir.join("trust.json");

    let key = KeyPair::generate().public();
    let peer = TrustedPeer {
        public_key: key,
        name: "Pixel 9".into(),
        endpoint: Some(Endpoint {
            address: "192.168.1.44".into(),
            port: 47654,
        }),
        paired_at: 1_700_000_000,
    };

    {
        let mut store = FileTrustStore::open(&path).unwrap();
        assert!(store.list().is_empty());
        store.add(peer.clone()).unwrap();
        assert_eq!(store.get(&key), Some(peer.clone()));
    }
    let mut reopened = FileTrustStore::open(&path).unwrap();
    assert_eq!(reopened.get(&key), Some(peer.clone()));
    assert_eq!(reopened.list(), vec![peer.clone()]);
    assert_eq!(reopened.get(&KeyPair::generate().public()), None);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "trust store file must be private");
    }

    reopened.forget(&key).unwrap();
    assert!(reopened.get(&key).is_none());
    drop(reopened);
    let empty = FileTrustStore::open(&path).unwrap();
    assert!(empty.list().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn usb_pairing_uses_no_token_and_pins_trust_only_after_both_confirm() {
    let now = 1_700_000_000;
    let host_id = KeyPair::generate();
    let companion_id = KeyPair::generate();
    let host_pub = host_id.public();
    let companion_pub = companion_id.public();

    let mut host = PairingHost::new_usb(host_id.clone()).unwrap();
    let mut companion = PairingCompanion::new_usb(companion_id.clone(), now + 1).unwrap();
    assert!(host.payload().is_none());
    assert!(companion.payload().is_none());

    let hello = companion.hello();
    assert_eq!(hello.token_proof, None);
    let hello_bytes = encode_pairing_message(&PairingMessage::Hello(hello)).unwrap();
    let hello_text = String::from_utf8(hello_bytes.clone()).unwrap();
    assert!(!hello_text.contains("token_proof"));
    let PairingMessage::Hello(hello) = decode_pairing_message(&hello_bytes).unwrap() else {
        panic!("expected hello");
    };

    let response = host.handle_hello(&hello, now + 1).unwrap();
    assert_eq!(response.token_proof, None);
    let response_bytes =
        encode_pairing_message(&PairingMessage::Response(response.clone())).unwrap();
    assert!(!String::from_utf8(response_bytes)
        .unwrap()
        .contains("token_proof"));
    companion.handle_response(&response).unwrap();

    assert_eq!(host.sas().unwrap(), companion.sas().unwrap());
    assert_eq!(host.sas_digits().unwrap(), companion.sas_digits().unwrap());
    assert!(host.trusted_peer().is_none());
    assert!(companion.trusted_peer().is_none());

    let companion_confirm = companion.confirm_sas().unwrap();
    host.handle_confirm(&companion_confirm).unwrap();
    assert!(host.trusted_peer().is_none());
    let host_confirm = host.confirm_sas().unwrap();
    companion.handle_confirm(&host_confirm).unwrap();

    let host_trust = host.trusted_peer().unwrap();
    let companion_trust = companion.trusted_peer().unwrap();
    assert_eq!(host_trust.public_key, companion_pub);
    assert_eq!(companion_trust.public_key, host_pub);
    assert_eq!(companion_trust.endpoint, None);
}

#[test]
fn usb_and_qr_pairing_require_their_own_token_mode() {
    let host_id = KeyPair::generate();
    let companion_id = KeyPair::generate();
    let payload = PairingPayload::generate("127.0.0.1", 9000, host_id.public(), 1_000).unwrap();
    let qr_companion = PairingCompanion::new(companion_id.clone(), payload.clone(), 1_000).unwrap();
    let mut usb_host = PairingHost::new_usb(host_id.clone()).unwrap();
    // A QR hello carries a token proof and must not be accepted by USB pairing.
    assert!(matches!(
        usb_host.handle_hello(&qr_companion.hello(), 1_000),
        Err(ProtocolError::UnexpectedMessage)
    ));

    let usb_companion = PairingCompanion::new_usb(companion_id, 1_000).unwrap();
    let mut qr_host = PairingHost::new(host_id, payload).unwrap();
    // A USB hello has no token proof and must not be accepted by QR pairing.
    assert!(matches!(
        qr_host.handle_hello(&usb_companion.hello(), 1_000),
        Err(ProtocolError::InvalidTokenProof)
    ));
}
