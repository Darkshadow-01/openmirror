use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use openmirror_core::crypto::keypair::KeyPair;
use openmirror_core::pairing::{
    decode_pairing_message, encode_pairing_message, PairingCompanion, PairingMessage, Role,
};
use openmirror_core::session::EncryptedSession;
use openmirror_core::trust::{Endpoint, InMemoryTrustStore};
use openmirror_core::video::decode_video_capability;
use openmirror_core::wire::{Frame, FrameKind};
use openmirror_desktop::adb::{AdbLinkState, AdbManager, AdbRunner};
use openmirror_desktop::host::{HostSession, HostStatus, Link};
use openmirror_desktop::link::TcpLink;

const NOW: u64 = 1_700_000_000;

#[derive(Clone)]
struct FakeRunner {
    calls: Arc<Mutex<Vec<Vec<String>>>>,
}

impl AdbRunner for FakeRunner {
    fn devices(&self) -> Result<String, String> {
        Ok("List of devices attached\nADB123\tdevice model:Pixel\n".into())
    }

    fn run(&self, args: &[String]) -> Result<String, String> {
        self.calls.lock().unwrap().push(args.to_vec());
        Ok(String::new())
    }
}

#[test]
fn adb_manager_loopback_link_pairs_with_sas_and_relaunches_after_drop() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let host_identity = KeyPair::generate();
    let mut session = HostSession::new(
        host_identity,
        Box::new(InMemoryTrustStore::new()),
        Endpoint {
            address: "127.0.0.1".into(),
            port,
        },
        NOW,
    )
    .unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let fake = FakeRunner {
        calls: calls.clone(),
    };
    let mut adb = AdbManager::with_runner(port, Box::new(fake));
    let t0 = Instant::now();
    let payload_json = session.qr_payload().encode().unwrap();
    adb.poll(t0, false, Some(&payload_json));

    assert_eq!(
        *adb.state(),
        AdbLinkState::WaitingForCompanion {
            serial: "ADB123".into()
        }
    );
    {
        let calls = calls.lock().unwrap();
        assert!(calls
            .iter()
            .any(|args| args.iter().any(|arg| arg == "reverse")));
        let launch = calls
            .iter()
            .find(|args| args.iter().any(|arg| arg == "am"))
            .expect("am start launch");
        assert!(launch.iter().any(|arg| arg == "openmirror.adb.port"));
        assert!(launch.iter().any(|arg| arg == "openmirror.pairing_payload"));
    }

    // Companion dials loopback after adb reverse; Host accepts on its existing listener.
    let client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let (server, _) = listener.accept().unwrap();
    session.attach_link(Box::new(TcpLink::new(server).unwrap()));
    let mut client_link = TcpLink::new(client).unwrap();

    let companion_id = KeyPair::generate();
    let mut companion =
        PairingCompanion::new(companion_id.clone(), session.qr_payload().clone(), NOW).unwrap();
    client_link
        .send_frame(&Frame {
            kind: FrameKind::Pairing,
            payload: encode_pairing_message(&PairingMessage::Hello(companion.hello())).unwrap(),
        })
        .unwrap();
    session.poll(NOW, Duration::from_millis(50));
    let response_frame = client_link
        .recv_frame(Duration::from_millis(500))
        .unwrap()
        .expect("host pairing response");
    let PairingMessage::Response(response) =
        decode_pairing_message(&response_frame.payload).unwrap()
    else {
        panic!("expected pairing response");
    };
    companion.handle_response(&response).unwrap();
    assert!(matches!(
        session.snapshot().status,
        HostStatus::PairingSas { .. }
    ));

    client_link
        .send_frame(&Frame {
            kind: FrameKind::Pairing,
            payload: encode_pairing_message(&PairingMessage::Confirm(
                companion.confirm_sas().unwrap(),
            ))
            .unwrap(),
        })
        .unwrap();
    session.poll(NOW, Duration::from_millis(50));
    session.confirm_sas(NOW).unwrap();
    let confirm_frame = client_link
        .recv_frame(Duration::from_millis(500))
        .unwrap()
        .expect("host confirm");
    let PairingMessage::Confirm(host_confirm) =
        decode_pairing_message(&confirm_frame.payload).unwrap()
    else {
        panic!("expected host confirm");
    };
    companion.handle_confirm(&host_confirm).unwrap();
    assert!(companion.is_complete());

    let capability_frame = client_link
        .recv_frame(Duration::from_millis(500))
        .unwrap()
        .expect("host capability");
    assert_eq!(capability_frame.kind, FrameKind::Capability);
    let mut encrypted = EncryptedSession::new(companion.session_keys().unwrap(), Role::Companion);
    let opened = encrypted.open(&capability_frame).unwrap();
    assert!(decode_video_capability(&opened.payload)
        .unwrap()
        .supports_h264());
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert_eq!(session.trusted_peers().len(), 1);
    assert_eq!(session.trusted_peers()[0].public_key, companion_id.public());
    assert_eq!(session.trusted_peers()[0].endpoint, None);

    // Link is marked connected; dropping the loopback link returns to reconnecting and relaunches.
    adb.poll(t0 + Duration::from_millis(100), true, Some(&payload_json));
    assert_eq!(
        *adb.state(),
        AdbLinkState::Connected {
            serial: "ADB123".into()
        }
    );
    drop(client_link);
    session.poll(NOW + 1, Duration::from_millis(50));
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
    let launches_before = calls
        .lock()
        .unwrap()
        .iter()
        .filter(|args| args.iter().any(|arg| arg == "am"))
        .count();
    adb.poll(t0 + Duration::from_millis(200), false, Some(&payload_json));
    assert_eq!(
        *adb.state(),
        AdbLinkState::WaitingForCompanion {
            serial: "ADB123".into()
        }
    );
    let launches_after = calls
        .lock()
        .unwrap()
        .iter()
        .filter(|args| args.iter().any(|arg| arg == "am"))
        .count();
    assert_eq!(launches_after, launches_before + 1);
}
