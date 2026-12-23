// QR-code LAN pairing (PRD F3.8) plus the unchanged SAS/TOFU fallback.
// Covers URI parsing, HMAC identity binding, single-use replay, TTL expiry,
// failed-attempt overflow, wrong identity/proof and loopback QUIC handshakes.

use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use openmirror_core::crypto::keypair::KeyPair;
use openmirror_core::discovery::qr_pairing::{
    now_ms, QrPairingMode, QrPairingOffer, QrPairingProof, QR_PAIRING_DEFAULT_TTL_MS,
    QR_PAIRING_MAX_FAILED_ATTEMPTS, QR_PAIRING_MAX_TTL_MS, QR_PAIRING_SECRET_BYTES,
};
use openmirror_core::error::PairingError;
use openmirror_core::transport::quic::{connect, QuicConfig, QuicServer, QuicTransport};
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(5);

fn make_offer(
    desktop: &KeyPair,
    host: &str,
    port: u16,
    secret: [u8; QR_PAIRING_SECRET_BYTES],
    expires_at_ms: u64,
) -> QrPairingOffer {
    QrPairingOffer::new(desktop.public(), host, port, secret, expires_at_ms).unwrap()
}

fn mode(offer: QrPairingOffer) -> Arc<StdMutex<QrPairingMode>> {
    Arc::new(StdMutex::new(
        QrPairingMode::with_default_attempts(offer).unwrap(),
    ))
}

#[test]
fn uri_round_trips_and_rejects_malformed_input() {
    let desktop = KeyPair::from_private_bytes([0x11; 32]);
    let secret = [0x22; QR_PAIRING_SECRET_BYTES];
    let offer = make_offer(&desktop, "192.168.1.20", 7200, secret, 1_700_000_000_000);
    let uri = offer.encode_uri();
    assert!(uri.starts_with("openmirror://pair?v=1&host=192.168.1.20&port=7200&pk="));
    assert!(uri.ends_with("&exp=1700000000000"));
    let parsed = QrPairingOffer::parse_uri(&uri).unwrap();
    assert_eq!(parsed.desktop_public(), desktop.public());
    assert_eq!(parsed.host(), "192.168.1.20");
    assert_eq!(parsed.port(), 7200);
    assert_eq!(parsed.secret(), &secret);
    assert_eq!(parsed.expires_at_ms(), 1_700_000_000_000);
    assert_eq!(parsed.encode_uri(), uri);

    // Strict parser: wrong prefix, missing/duplicate/unknown fields, bad keys.
    let cases = [
        uri.replacen("openmirror://", "http://", 1),
        uri.replace("&port=7200", ""),
        uri.replace("port=7200", "port=7200&port=7200"),
        uri.replace("&exp=", "&extra=1&exp="),
        uri.replace("host=192.168.1.20", "host=bad/host"),
        uri.replace("secret=", "secret=AAAA"),
        uri.replace("?v=1", "?v=2"),
        uri.replace("&port=7200", "&port=0"),
        format!("{uri}&"),
    ];
    for case in cases {
        assert!(
            QrPairingOffer::parse_uri(&case).is_err(),
            "malformed URI accepted: {case}"
        );
    }
}

#[test]
fn ttl_bounds_and_expiry_are_enforced() {
    let desktop = KeyPair::generate();
    assert!(matches!(
        QrPairingOffer::generate(desktop.public(), "10.0.0.2", 7200, 0, 1000),
        Err(PairingError::InvalidTtl)
    ));
    assert!(matches!(
        QrPairingOffer::generate(
            desktop.public(),
            "10.0.0.2",
            7200,
            QR_PAIRING_MAX_TTL_MS + 1,
            1000
        ),
        Err(PairingError::InvalidTtl)
    ));
    let offer = QrPairingOffer::generate(
        desktop.public(),
        "10.0.0.2",
        7200,
        QR_PAIRING_DEFAULT_TTL_MS,
        10_000,
    )
    .unwrap();
    assert_eq!(offer.expires_at_ms(), 10_000 + QR_PAIRING_DEFAULT_TTL_MS);
    assert!(!offer.is_expired(offer.expires_at_ms() - 1));
    assert!(offer.is_expired(offer.expires_at_ms()));

    let device = KeyPair::generate();
    let mut expired = QrPairingMode::with_default_attempts(offer).unwrap();
    let proof = expired.offer().proof_for(&device.public());
    assert!(matches!(
        expired.verify_proof(expired.offer().expires_at_ms(), &device.public(), &proof),
        Err(PairingError::Expired)
    ));
    assert!(!expired.is_active(now_ms()));
    assert!(matches!(
        expired.verify_proof(0, &device.public(), &proof),
        Err(PairingError::Inactive)
    ));

    // Device side exits pairing mode on expiry before issuing a proof.
    let offer = make_offer(&desktop, "10.0.0.2", 7200, [9; 16], 500);
    let mut issuer = QrPairingMode::with_default_attempts(offer).unwrap();
    assert!(!issuer.poll(500));
    assert!(matches!(
        issuer.issue_proof(500, &desktop.public(), &device.public()),
        Err(PairingError::Inactive)
    ));
}

#[test]
fn proof_binds_both_identities_and_is_single_use() {
    let desktop = KeyPair::generate();
    let device = KeyPair::generate();
    let attacker = KeyPair::generate();
    let expires = now_ms() + 60_000;
    let offer = make_offer(&desktop, "10.0.0.2", 7200, [0x5A; 16], expires);
    let mut verifier = QrPairingMode::with_default_attempts(offer.clone()).unwrap();
    let valid = offer.proof_for(&device.public());

    // Wrong device identity and tampered MAC are rejected without consuming.
    assert!(matches!(
        verifier.verify_proof(now_ms(), &attacker.public(), &valid),
        Err(PairingError::ProofMismatch)
    ));
    let mut tampered = valid;
    tampered.mac[0] ^= 1;
    assert!(matches!(
        verifier.verify_proof(now_ms(), &device.public(), &tampered),
        Err(PairingError::ProofMismatch)
    ));
    assert_eq!(verifier.failed_attempts(), 2);
    assert!(verifier.is_active(now_ms()));

    assert!(verifier
        .verify_proof(now_ms(), &device.public(), &valid)
        .is_ok());
    assert!(!verifier.is_active(now_ms()));
    // Replay of the same proof after success is rejected.
    assert!(matches!(
        verifier.verify_proof(now_ms(), &device.public(), &valid),
        Err(PairingError::Inactive)
    ));

    // Device side rejects a different desktop identity and consumes once done.
    let mut issuer = QrPairingMode::with_default_attempts(offer).unwrap();
    assert!(matches!(
        issuer.issue_proof(now_ms(), &attacker.public(), &device.public()),
        Err(PairingError::IdentityMismatch)
    ));
    let proof = issuer
        .issue_proof(now_ms(), &desktop.public(), &device.public())
        .unwrap();
    assert_eq!(proof, valid);
    issuer.complete_issuer();
    assert!(!issuer.is_active(now_ms()));
    assert!(matches!(
        issuer.issue_proof(now_ms(), &desktop.public(), &device.public()),
        Err(PairingError::Inactive)
    ));
    assert!(matches!(
        QrPairingProof::decode(&[1u8; 4]),
        Err(PairingError::InvalidProof(_))
    ));
}

#[test]
fn failed_attempt_overflow_exits_pairing_mode() {
    let desktop = KeyPair::generate();
    let device = KeyPair::generate();
    let expires = now_ms() + 60_000;
    let offer = make_offer(&desktop, "10.0.0.2", 7200, [0x33; 16], expires);
    let mut verifier = QrPairingMode::with_default_attempts(offer.clone()).unwrap();
    let good = offer.proof_for(&device.public());
    let bad = QrPairingProof {
        version: 1,
        mac: [0; 32],
    };
    for attempt in 1..QR_PAIRING_MAX_FAILED_ATTEMPTS {
        assert!(matches!(
            verifier.verify_proof(now_ms(), &device.public(), &bad),
            Err(PairingError::ProofMismatch)
        ));
        assert_eq!(verifier.failed_attempts(), attempt);
        assert!(verifier.is_active(now_ms()));
    }
    assert!(matches!(
        verifier.verify_proof(now_ms(), &device.public(), &bad),
        Err(PairingError::TooManyAttempts)
    ));
    assert!(!verifier.is_active(now_ms()));
    // Even the correct proof is rejected after overflow.
    assert!(matches!(
        verifier.verify_proof(now_ms(), &device.public(), &good),
        Err(PairingError::Inactive)
    ));

    let mut issuer = QrPairingMode::with_default_attempts(offer).unwrap();
    for _ in 0..QR_PAIRING_MAX_FAILED_ATTEMPTS - 1 {
        let wrong_desktop = KeyPair::generate();
        assert!(matches!(
            issuer.issue_proof(now_ms(), &wrong_desktop.public(), &device.public()),
            Err(PairingError::IdentityMismatch)
        ));
    }
    let wrong_desktop = KeyPair::generate();
    assert!(matches!(
        issuer.issue_proof(now_ms(), &wrong_desktop.public(), &device.public()),
        Err(PairingError::TooManyAttempts)
    ));
    assert!(!issuer.is_active(now_ms()));
}

async fn try_pairing(
    desktop: &KeyPair,
    device: &KeyPair,
    desktop_offer: QrPairingOffer,
    device_offer: QrPairingOffer,
) -> (Result<QuicTransport, String>, Result<QuicTransport, String>) {
    let desktop_mode = mode(desktop_offer);
    let device_mode = mode(device_offer);
    let mut device_config = QuicConfig::new(device.clone(), "phone");
    device_config.pairing = Some(device_mode);
    let server = QuicServer::bind("127.0.0.1:0".parse().unwrap(), device_config).unwrap();
    let addr = server.local_addr().unwrap();

    let mut desktop_config = QuicConfig::new(desktop.clone(), "desktop");
    desktop_config.pairing = Some(desktop_mode);
    let (client, accepted) = tokio::join!(
        timeout(WAIT, connect(addr, desktop_config)),
        timeout(WAIT, server.accept())
    );
    (
        client
            .expect("connect timeout")
            .map_err(|e| e.to_string()),
        accepted
            .expect("accept timeout")
            .map_err(|e| e.to_string()),
    )
}

#[tokio::test]
async fn qr_pairing_loopback_unlocks_both_sides_and_is_single_use() {
    let desktop = KeyPair::generate();
    let device = KeyPair::generate();
    let expires = now_ms() + 60_000;
    let desktop_offer = make_offer(&desktop, "127.0.0.1", 7200, [0x44; 16], expires);
    let device_offer = QrPairingOffer::parse_uri(&desktop_offer.encode_uri()).unwrap();
    let desktop_mode = mode(desktop_offer);
    let device_mode = mode(device_offer);
    let mut device_config = QuicConfig::new(device.clone(), "phone");
    device_config.pairing = Some(device_mode.clone());
    let server = QuicServer::bind("127.0.0.1:0".parse().unwrap(), device_config).unwrap();
    let addr = server.local_addr().unwrap();

    let mut desktop_config = QuicConfig::new(desktop.clone(), "desktop");
    desktop_config.pairing = Some(desktop_mode.clone());
    let (client, accepted) = tokio::join!(
        timeout(WAIT, connect(addr, desktop_config)),
        timeout(WAIT, server.accept())
    );
    let client = client.expect("connect timeout").expect("desktop connect");
    let mut device_transport = accepted.expect("accept timeout").expect("device accept");

    assert!(!client.is_first_pairing());
    assert!(!device_transport.is_first_pairing());
    assert_eq!(client.peer_identity(), device.public().0);
    assert_eq!(device_transport.peer_identity(), desktop.public().0);
    assert!(!desktop_mode.lock().unwrap().is_active(now_ms()));
    assert!(!device_mode.lock().unwrap().is_active(now_ms()));

    // Data channels unlocked without SAS prompt.
    client.send_clipboard("paired").await.expect("send clipboard");
    let frame = timeout(WAIT, device_transport.recv())
        .await
        .expect("recv timeout")
        .expect("recv");
    assert_eq!(frame.stream_id, 4);
    let text = openmirror_core::protocol::control::parse_clipboard_event(&frame.payload).unwrap();
    assert_eq!(text, "paired");

    // Replay against the same (now inactive) pairing modes is rejected.
    let mut replay_server_config = QuicConfig::new(device, "phone");
    replay_server_config.pairing = Some(device_mode);
    let replay_server =
        QuicServer::bind("127.0.0.1:0".parse().unwrap(), replay_server_config).unwrap();
    let replay_addr = replay_server.local_addr().unwrap();
    let mut replay_config = QuicConfig::new(desktop, "desktop");
    replay_config.pairing = Some(desktop_mode);
    let (replay, replay_accepted) = tokio::join!(
        timeout(WAIT, connect(replay_addr, replay_config)),
        timeout(WAIT, replay_server.accept())
    );
    assert!(replay.expect("timeout").is_err(), "desktop replay rejected");
    assert!(
        replay_accepted.expect("timeout").is_err(),
        "device replay rejected"
    );
}

#[tokio::test]
async fn qr_pairing_rejects_wrong_proof_and_wrong_identity() {
    let desktop = KeyPair::generate();
    let device = KeyPair::generate();
    let attacker = KeyPair::generate();
    let expires = now_ms() + 60_000;

    // Wrong secret => HMAC mismatch.
    let desktop_offer = make_offer(&desktop, "127.0.0.1", 7200, [1; 16], expires);
    let device_offer = make_offer(&desktop, "127.0.0.1", 7200, [2; 16], expires);
    let (client, accepted) =
        try_pairing(&desktop, &device, desktop_offer, device_offer).await;
    assert!(client.is_err(), "wrong proof must fail on desktop");
    assert!(accepted.is_err(), "wrong proof must fail on device");

    // Wrong desktop identity on the device side.
    let desktop_offer = make_offer(&desktop, "127.0.0.1", 7200, [3; 16], expires);
    let device_offer = make_offer(&attacker, "127.0.0.1", 7200, [3; 16], expires);
    let (client, accepted) =
        try_pairing(&desktop, &device, desktop_offer, device_offer).await;
    assert!(client.is_err(), "wrong desktop identity must fail");
    assert!(accepted.is_err(), "device must reject desktop identity");

    // A different device that knows the QR secret is a legitimate pairing
    // and is pinned under its own identity (the QR commits only to desktop).
    let desktop_offer = make_offer(&desktop, "127.0.0.1", 7200, [5; 16], expires);
    let device_offer = make_offer(&desktop, "127.0.0.1", 7200, [5; 16], expires);
    let (client, accepted) =
        try_pairing(&desktop, &attacker, desktop_offer, device_offer).await;
    let client = client.expect("pairing with known secret succeeds");
    assert_eq!(client.peer_identity(), attacker.public().0);
    assert_eq!(
        accepted.expect("device accepts").peer_identity(),
        desktop.public().0
    );
}

#[tokio::test]
async fn qr_pairing_rejects_expired_offer() {
    let desktop = KeyPair::generate();
    let device = KeyPair::generate();
    let expired = now_ms().saturating_sub(1);
    let desktop_offer = make_offer(&desktop, "127.0.0.1", 7200, [4; 16], expired);
    let device_offer = make_offer(&desktop, "127.0.0.1", 7200, [4; 16], expired);
    let (client, accepted) = try_pairing(&desktop, &device, desktop_offer, device_offer).await;
    assert!(client.is_err(), "expired pairing must fail");
    assert!(accepted.is_err(), "expired pairing must fail on device");
}

#[tokio::test]
async fn sas_tofu_fallback_still_works_without_qr_mode() {
    let desktop = KeyPair::generate();
    let device = KeyPair::generate();
    let mut device_config = QuicConfig::new(device.clone(), "phone");
    device_config.expected_peer = Some(desktop.public().0);
    let server = QuicServer::bind("127.0.0.1:0".parse().unwrap(), device_config).unwrap();
    let addr = server.local_addr().unwrap();
    let desktop_config = QuicConfig::new(desktop.clone(), "desktop");
    let (client, accepted) = tokio::join!(
        timeout(WAIT, connect(addr, desktop_config)),
        timeout(WAIT, server.accept())
    );
    let mut client = client.expect("timeout").expect("connect");
    let _device = accepted.expect("timeout").expect("accept");
    assert!(client.is_first_pairing());
    assert!(client.send_clipboard("locked").await.is_err());
    client.confirm_sas().await.expect("confirm SAS");
    assert!(!client.is_first_pairing());
    client.send_clipboard("unlocked").await.expect("send after SAS");
}

#[tokio::test]
async fn pairing_frames_are_rejected_outside_pairing_mode() {
    let desktop = KeyPair::generate();
    let device = KeyPair::generate();
    let expires = now_ms() + 60_000;
    // Server is in pairing mode and sends its proof; a normal (non-pairing)
    // client must reject that pairing frame instead of treating it as data.
    let device_offer = make_offer(&desktop, "127.0.0.1", 7200, [6; 16], expires);
    let mut device_config = QuicConfig::new(device, "phone");
    device_config.pairing = Some(mode(device_offer));
    let server = QuicServer::bind("127.0.0.1:0".parse().unwrap(), device_config).unwrap();
    let addr = server.local_addr().unwrap();
    let desktop_config = QuicConfig::new(desktop, "desktop");
    let accept = tokio::spawn(async move { server.accept().await });
    let client = timeout(WAIT, connect(addr, desktop_config))
        .await
        .expect("timeout")
        .expect("connect");
    accept.abort();
    let mut client = client;
    let result = timeout(WAIT, client.recv())
        .await
        .expect("recv timeout");
    assert!(
        result.is_err(),
        "pairing frame must not be accepted outside pairing mode"
    );
}
