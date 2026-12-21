// Phase 2c (#65): mDNS discovery contract, saved LAN endpoints, and TOFU
// pairing. The browse socket is mdns-sd; these tests drive the real parse /
// validate / persist / pairing code with mocked service records and a
// loopback endpoint, and fail closed on every malformed input.

use std::collections::HashMap;
use std::sync::Mutex;

use openmirror_core::crypto::keypair::{KeyPair, PublicKey};
use openmirror_core::discovery::browser::endpoint_from_service;
use openmirror_core::discovery::pairing::{
    expected_peer, PairingSession, PairingStatus, PeerPinStore,
};
use openmirror_core::discovery::{
    capability_txt_names, discovery_fingerprint, parse_capability_txt, LanAdvertisement,
    LanEndpoint, Platform, DISCOVERY_FINGERPRINT_HEX_LEN, LAN_DEFAULT_PORT, LAN_SERVICE_TYPE,
    MAX_LABEL_BYTES, MAX_TXT_KEY_BYTES, MAX_TXT_RECORDS, MAX_TXT_VALUE_BYTES,
};
use openmirror_core::error::DiscoveryError;
use openmirror_core::protocol::continuity::KNOWN_CAPABILITIES;
use openmirror_core::storage::Database;

const FP: &str = "0011223344556677";

fn android_records() -> Vec<(&'static str, &'static str)> {
    vec![
        ("v", "2"),
        ("plat", "android"),
        ("fp", FP),
        ("caps", "video,audio,control,clip,notif,file"),
    ]
}

fn endpoint() -> LanEndpoint {
    LanEndpoint {
        fingerprint_hex: FP.to_string(),
        label: "Pixel 8".to_string(),
        platform: Platform::Android,
        capabilities: KNOWN_CAPABILITIES,
        host: "127.0.0.1".to_string(),
        port: LAN_DEFAULT_PORT,
    }
}

// ── TXT contract (PHASE_2 §1) ──────────────────────────────────────────────

#[test]
fn parse_txt_accepts_the_android_contract() {
    let ad = LanAdvertisement::parse_txt(android_records()).expect("valid records");
    assert_eq!(ad.platform, Platform::Android);
    assert_eq!(ad.fingerprint_hex, FP);
    assert_eq!(ad.capabilities, KNOWN_CAPABILITIES);
    assert_eq!(ad.port, LAN_DEFAULT_PORT);
}

#[test]
fn parse_txt_normalizes_uppercase_fingerprint() {
    let records = [
        ("v", "2"),
        ("plat", "ios"),
        ("fp", "AABBCCDDEEFF0011"),
        ("caps", ""),
    ];
    let ad = LanAdvertisement::parse_txt(records).expect("uppercase hex is normalized");
    assert_eq!(ad.platform, Platform::Ios);
    assert_eq!(ad.fingerprint_hex, "aabbccddeeff0011");
}

#[test]
fn parse_txt_rejects_out_of_range_version() {
    for version in ["", "0", "3", "v2", "2.0", "-1", "999999999999"] {
        let records = [
            ("v", version),
            ("plat", "android"),
            ("fp", FP),
            ("caps", ""),
        ];
        assert!(
            LanAdvertisement::parse_txt(records).is_err(),
            "version {version:?} must be rejected"
        );
    }
}

#[test]
fn parse_txt_rejects_unknown_platform() {
    let records = [("v", "2"), ("plat", "windows"), ("fp", FP), ("caps", "")];
    assert!(LanAdvertisement::parse_txt(records).is_err());
    assert!(LanAdvertisement::parse_txt([("v", "2"), ("fp", FP), ("caps", "")]).is_err());
}

#[test]
fn parse_txt_rejects_malformed_fingerprint() {
    for fp in [
        "",
        "001122334455667",
        "00112233445566778",
        "00112233445566zz",
        "00112233445566 7",
    ] {
        let records = [("v", "2"), ("plat", "android"), ("fp", fp), ("caps", "")];
        assert!(
            LanAdvertisement::parse_txt(records).is_err(),
            "fingerprint {fp:?} must be rejected"
        );
    }
}

#[test]
fn parse_txt_rejects_unknown_capability_name() {
    for caps in [
        "video,telepathy",
        "VIDEO",
        "video,",
        ",video",
        "video video",
    ] {
        let records = [("v", "2"), ("plat", "android"), ("fp", FP), ("caps", caps)];
        assert!(
            LanAdvertisement::parse_txt(records).is_err(),
            "caps {caps:?} must be rejected"
        );
    }
}

#[test]
fn parse_txt_accepts_empty_caps_as_none() {
    let records = [("v", "2"), ("plat", "android"), ("fp", FP), ("caps", "")];
    let ad = LanAdvertisement::parse_txt(records).expect("empty caps is zero capabilities");
    assert_eq!(ad.capabilities, 0);
}

#[test]
fn parse_txt_ignores_unknown_keys_but_bounds_them() {
    let records = [
        ("v", "2"),
        ("plat", "android"),
        ("fp", FP),
        ("caps", ""),
        ("x", "y"),
    ];
    assert!(LanAdvertisement::parse_txt(records).is_ok());

    let long_key = "k".repeat(MAX_TXT_KEY_BYTES + 1);
    let records = [
        ("v", "2"),
        ("plat", "android"),
        ("fp", FP),
        ("caps", ""),
        (long_key.as_str(), "y"),
    ];
    assert!(LanAdvertisement::parse_txt(records).is_err());
}

#[test]
fn parse_txt_enforces_record_and_value_bounds() {
    let long_value = "v".repeat(MAX_TXT_VALUE_BYTES + 1);
    let records = [
        ("v", "2"),
        ("plat", "android"),
        ("fp", FP),
        ("caps", ""),
        ("x", long_value.as_str()),
    ];
    assert!(LanAdvertisement::parse_txt(records).is_err());

    let mut many: Vec<(String, String)> = Vec::new();
    for i in 0..MAX_TXT_RECORDS {
        many.push((format!("x{i}"), String::new()));
    }
    many.push(("v".into(), "2".into()));
    many.push(("plat".into(), "android".into()));
    many.push(("fp".into(), FP.into()));
    many.push(("caps".into(), String::new()));
    let borrowed: Vec<(&str, &str)> = many.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert!(LanAdvertisement::parse_txt(borrowed).is_err());
}

#[test]
fn parse_txt_rejects_duplicate_keys() {
    let records = [
        ("v", "2"),
        ("plat", "android"),
        ("plat", "ios"),
        ("fp", FP),
        ("caps", ""),
    ];
    assert!(LanAdvertisement::parse_txt(records).is_err());
}

#[test]
fn encode_txt_emits_the_contract() {
    let ad = LanAdvertisement {
        platform: Platform::Android,
        fingerprint_hex: FP.to_string(),
        capabilities: KNOWN_CAPABILITIES,
        port: LAN_DEFAULT_PORT,
    };
    assert_eq!(
        ad.encode_txt().expect("valid advertisement"),
        vec![
            ("v".to_string(), "2".to_string()),
            ("plat".to_string(), "android".to_string()),
            ("fp".to_string(), FP.to_string()),
            (
                "caps".to_string(),
                "video,audio,control,clip,notif,file".to_string()
            ),
        ]
    );
}

#[test]
fn encode_txt_rejects_invalid_advertisement() {
    let base = LanAdvertisement {
        platform: Platform::Android,
        fingerprint_hex: FP.to_string(),
        capabilities: KNOWN_CAPABILITIES,
        port: LAN_DEFAULT_PORT,
    };
    let mut bad = base.clone();
    bad.fingerprint_hex = "not-a-fingerprint".into();
    assert!(bad.encode_txt().is_err());

    let mut bad = base.clone();
    bad.port = 0;
    assert!(bad.encode_txt().is_err());

    let mut bad = base.clone();
    bad.capabilities = KNOWN_CAPABILITIES | (1 << 31);
    assert!(bad.encode_txt().is_err());

    assert!(base.encode_txt().is_ok());
}

#[test]
fn encode_parse_round_trip_preserves_advertisement() {
    let ad = LanAdvertisement {
        platform: Platform::Ios,
        fingerprint_hex: "aabbccddeeff0011".into(),
        capabilities: openmirror_core::protocol::continuity::CAPABILITY_VIDEO
            | openmirror_core::protocol::continuity::CAPABILITY_CLIPBOARD,
        port: 7200,
    };
    let txt = ad.encode_txt().expect("encode");
    let records: Vec<(&str, &str)> = txt.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(LanAdvertisement::parse_txt(records).expect("parse"), ad);
}

#[test]
fn capability_helpers_match_the_wire_mask() {
    assert_eq!(parse_capability_txt("video,audio"), Some(3));
    assert_eq!(parse_capability_txt(""), Some(0));
    assert_eq!(parse_capability_txt("video,unknown"), None);
    assert_eq!(
        capability_txt_names(KNOWN_CAPABILITIES),
        "video,audio,control,clip,notif,file"
    );
    assert_eq!(capability_txt_names(0), "");
}

#[test]
fn discovery_fingerprint_is_truncated_sha256_of_the_identity_key() {
    // SHA-256 of 32 zero bytes, first 8 bytes — independent known literal.
    let public = PublicKey([0u8; 32]);
    let fp = discovery_fingerprint(&public);
    assert_eq!(fp, "66687aadf862bd77");
    assert_eq!(fp.len(), DISCOVERY_FINGERPRINT_HEX_LEN);
}

// ── Endpoint validation ────────────────────────────────────────────────────

#[test]
fn endpoint_validation_accepts_a_valid_endpoint() {
    endpoint().validate().expect("valid endpoint");
}

#[test]
fn endpoint_validation_fails_closed() {
    let mut bad = endpoint();
    bad.host = String::new();
    assert!(bad.validate().is_err());

    let mut bad = endpoint();
    bad.host = "127.0.0.1\nattacker".into();
    assert!(bad.validate().is_err());

    let mut bad = endpoint();
    bad.host = "h".repeat(256);
    assert!(bad.validate().is_err());

    let mut bad = endpoint();
    bad.label = "  ".into();
    assert!(bad.validate().is_err());

    let mut bad = endpoint();
    bad.label = "l".repeat(MAX_LABEL_BYTES + 1);
    assert!(bad.validate().is_err());

    let mut bad = endpoint();
    bad.label = "bad\u{7f}label".into();
    assert!(bad.validate().is_err());

    let mut bad = endpoint();
    bad.port = 0;
    assert!(bad.validate().is_err());

    let mut bad = endpoint();
    bad.fingerprint_hex = "AABBCCDDEEFF0011".into();
    assert!(bad.validate().is_err());

    let mut bad = endpoint();
    bad.capabilities = KNOWN_CAPABILITIES | (1 << 31);
    assert!(bad.validate().is_err());
}

// ── Saved LAN endpoints (SQLite; no key material) ──────────────────────────

#[test]
fn saved_endpoints_round_trip_through_sqlite() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::new(dir.path().join("lan.db")).unwrap();
    assert!(db.list_lan_endpoints().unwrap().is_empty());
    assert!(db.get_lan_endpoint(FP).unwrap().is_none());

    db.save_lan_endpoint(&endpoint()).unwrap();
    assert_eq!(db.list_lan_endpoints().unwrap(), vec![endpoint()]);
    assert_eq!(db.get_lan_endpoint(FP).unwrap(), Some(endpoint()));

    assert!(db.delete_lan_endpoint(FP).unwrap());
    assert!(!db.delete_lan_endpoint(FP).unwrap());
    assert!(db.list_lan_endpoints().unwrap().is_empty());
}

#[test]
fn saved_endpoint_upsert_updates_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::new(dir.path().join("lan.db")).unwrap();
    db.save_lan_endpoint(&endpoint()).unwrap();

    let mut moved = endpoint();
    moved.label = "Pixel 8 Pro".into();
    moved.host = "192.168.1.20".into();
    moved.port = 7300;
    moved.capabilities = 1;
    db.save_lan_endpoint(&moved).unwrap();

    assert_eq!(db.list_lan_endpoints().unwrap(), vec![moved]);
}

#[test]
fn invalid_endpoint_is_not_persisted() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::new(dir.path().join("lan.db")).unwrap();
    let mut bad = endpoint();
    bad.host = "127.0.0.1\n".into();
    assert!(db.save_lan_endpoint(&bad).is_err());
    assert!(db.list_lan_endpoints().unwrap().is_empty());
}

#[test]
fn sqlite_lan_endpoints_store_no_key_material() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::new(dir.path().join("lan.db")).unwrap();
    db.save_lan_endpoint(&endpoint()).unwrap();

    let conn = rusqlite::Connection::open(dir.path().join("lan.db")).unwrap();
    let columns: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('lan_endpoints') ORDER BY cid")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        columns,
        vec![
            "fingerprint_hex",
            "label",
            "platform",
            "capabilities",
            "host",
            "port",
            "last_seen_at",
        ]
    );
    for column in &columns {
        assert!(
            !column.contains("key") && !column.contains("secret") && !column.contains("token"),
            "lan_endpoints must never store key material ({column})"
        );
    }
}

#[test]
fn corrupt_saved_endpoint_rows_are_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::new(dir.path().join("lan.db")).unwrap();
    db.save_lan_endpoint(&endpoint()).unwrap();
    let conn = rusqlite::Connection::open(dir.path().join("lan.db")).unwrap();
    conn.execute(
        "INSERT INTO lan_endpoints (fingerprint_hex, label, platform, capabilities, host, port, last_seen_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![
            "ffffffffffffffff",
            "bad\nlabel",
            "android",
            KNOWN_CAPABILITIES as i64,
            "127.0.0.1",
            LAN_DEFAULT_PORT as i64,
            1i64
        ],
    )
    .unwrap();
    drop(conn);

    assert_eq!(db.list_lan_endpoints().unwrap(), vec![endpoint()]);
    assert!(db.get_lan_endpoint("ffffffffffffffff").is_err());
}

// ── TOFU pairing with SAS ──────────────────────────────────────────────────

#[derive(Default)]
struct MemoryPins(Mutex<HashMap<String, PublicKey>>);

impl PeerPinStore for MemoryPins {
    fn pinned_key(&self, fingerprint_hex: &str) -> Result<Option<PublicKey>, DiscoveryError> {
        Ok(self.0.lock().unwrap().get(fingerprint_hex).copied())
    }

    fn pin_key(&self, fingerprint_hex: &str, key: &PublicKey) -> Result<(), DiscoveryError> {
        self.0
            .lock()
            .unwrap()
            .insert(fingerprint_hex.to_string(), *key);
        Ok(())
    }

    fn unpin(&self, fingerprint_hex: &str) -> Result<(), DiscoveryError> {
        self.0.lock().unwrap().remove(fingerprint_hex);
        Ok(())
    }
}

#[test]
fn pairing_confirm_pins_peer_key_on_first_trust() {
    let desktop = KeyPair::generate();
    let phone = KeyPair::generate();
    let pins = MemoryPins::default();
    let session = PairingSession::begin(endpoint(), desktop.public(), phone.public()).unwrap();

    assert_eq!(session.sas().split(' ').count(), 6);
    assert_eq!(
        session.confirm(&pins, true).unwrap(),
        PairingStatus::Trusted
    );
    assert_eq!(pins.pinned_key(FP).unwrap(), Some(phone.public()));
}

#[test]
fn pairing_reject_does_not_pin() {
    let desktop = KeyPair::generate();
    let phone = KeyPair::generate();
    let pins = MemoryPins::default();
    let session = PairingSession::begin(endpoint(), desktop.public(), phone.public()).unwrap();

    assert_eq!(
        session.confirm(&pins, false).unwrap(),
        PairingStatus::Rejected
    );
    assert_eq!(pins.pinned_key(FP).unwrap(), None);
}

#[test]
fn pairing_reconnect_with_pinned_key_is_silent() {
    let desktop = KeyPair::generate();
    let phone = KeyPair::generate();
    let pins = MemoryPins::default();
    assert_eq!(expected_peer(&pins, &endpoint()).unwrap(), None);

    let session = PairingSession::begin(endpoint(), desktop.public(), phone.public()).unwrap();
    session.confirm(&pins, true).unwrap();

    assert!(PairingSession::is_known_peer(&endpoint(), &phone.public(), &pins).unwrap());
    // The pinned key is what the QUIC client passes as `expected_peer`.
    assert_eq!(
        expected_peer(&pins, &endpoint()).unwrap(),
        Some(phone.public().0)
    );
    let again = PairingSession::begin(endpoint(), desktop.public(), phone.public()).unwrap();
    assert_eq!(
        again.confirm(&pins, true).unwrap(),
        PairingStatus::AlreadyTrusted
    );
}

#[test]
fn pairing_key_mismatch_fails_closed() {
    let desktop = KeyPair::generate();
    let phone = KeyPair::generate();
    let attacker = KeyPair::generate();
    let pins = MemoryPins::default();
    pins.pin_key(FP, &phone.public()).unwrap();

    let session = PairingSession::begin(endpoint(), desktop.public(), attacker.public()).unwrap();
    assert!(matches!(
        session.confirm(&pins, true),
        Err(DiscoveryError::PeerKeyMismatch)
    ));
    assert_eq!(
        pins.pinned_key(FP).unwrap(),
        Some(phone.public()),
        "a mismatched key must never overwrite the pinned key"
    );
    assert!(!PairingSession::is_known_peer(&endpoint(), &attacker.public(), &pins).unwrap());
}

#[test]
fn pairing_sas_matches_on_both_sides() {
    let desktop = KeyPair::generate();
    let phone = KeyPair::generate();
    let from_desktop = PairingSession::begin(endpoint(), desktop.public(), phone.public()).unwrap();
    let from_phone = PairingSession::begin(endpoint(), phone.public(), desktop.public()).unwrap();
    assert_eq!(from_desktop.sas(), from_phone.sas());
}

#[test]
fn pairing_rejects_an_invalid_endpoint() {
    let desktop = KeyPair::generate();
    let phone = KeyPair::generate();
    let mut bad = endpoint();
    bad.port = 0;
    assert!(PairingSession::begin(bad, desktop.public(), phone.public()).is_err());
}

// ── Mocked mDNS records → persistence → pairing (loopback endpoint) ────────

#[test]
fn mocked_discovery_to_pairing_integration() {
    let records = android_records();
    let discovered = endpoint_from_service(
        LAN_SERVICE_TYPE,
        "Pixel 8._openmirror._tcp.local.",
        "127.0.0.1",
        LAN_DEFAULT_PORT,
        &records,
    )
    .expect("mocked service resolves");
    assert_eq!(discovered.host, "127.0.0.1");
    assert_eq!(discovered.label, "Pixel 8");

    let dir = tempfile::tempdir().unwrap();
    let db = Database::new(dir.path().join("lan.db")).unwrap();
    db.save_lan_endpoint(&discovered).unwrap();
    assert_eq!(db.list_lan_endpoints().unwrap(), vec![discovered.clone()]);

    let desktop = KeyPair::generate();
    let phone = KeyPair::generate();
    let pins = MemoryPins::default();
    let session =
        PairingSession::begin(discovered.clone(), desktop.public(), phone.public()).unwrap();
    assert_eq!(
        session.confirm(&pins, true).unwrap(),
        PairingStatus::Trusted
    );
    assert!(PairingSession::is_known_peer(&discovered, &phone.public(), &pins).unwrap());

    pins.unpin(FP).unwrap();
    assert!(!PairingSession::is_known_peer(&discovered, &phone.public(), &pins).unwrap());
    assert!(db.delete_lan_endpoint(FP).unwrap());
}

#[test]
fn endpoint_from_service_accepts_the_android_service_type_alias() {
    // The Android advertiser registers `_openmirror._tcp.`; mDNS appends
    // `.local`, so both spellings name the same service.
    let records = android_records();
    let endpoint = endpoint_from_service(
        "_openmirror._tcp.",
        "Pixel._openmirror._tcp.local.",
        "127.0.0.1",
        LAN_DEFAULT_PORT,
        &records,
    )
    .expect("android service type alias is accepted");
    assert_eq!(endpoint.fingerprint_hex, FP);
}

#[test]
fn endpoint_from_service_rejects_foreign_service_type() {
    let records = android_records();
    assert!(endpoint_from_service(
        "_other._tcp.local.",
        "Pixel._other._tcp.local.",
        "127.0.0.1",
        LAN_DEFAULT_PORT,
        &records,
    )
    .is_err());
    assert!(endpoint_from_service(
        "_openmirror._udp.local.",
        "Pixel._openmirror._udp.local.",
        "127.0.0.1",
        LAN_DEFAULT_PORT,
        &records,
    )
    .is_err());
}

#[test]
fn endpoint_from_service_rejects_invalid_txt_and_ports() {
    let bad_txt = [("v", "3"), ("plat", "android"), ("fp", FP), ("caps", "")];
    assert!(endpoint_from_service(
        LAN_SERVICE_TYPE,
        "Pixel._openmirror._tcp.local.",
        "127.0.0.1",
        7200,
        &bad_txt,
    )
    .is_err());
    assert!(endpoint_from_service(
        LAN_SERVICE_TYPE,
        "Pixel._openmirror._tcp.local.",
        "127.0.0.1",
        0,
        &android_records(),
    )
    .is_err());
    assert!(endpoint_from_service(
        LAN_SERVICE_TYPE,
        "Pixel._openmirror._tcp.local.",
        "",
        7200,
        &android_records(),
    )
    .is_err());
}
