use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use openmirror_core::crypto::keypair::KeyPair;
use openmirror_core::notification::{encode_notification, NotificationPayload};
use openmirror_core::pairing::{
    decode_pairing_message, encode_pairing_message, PairingCompanion, PairingMessage, Role,
};
use openmirror_core::session::EncryptedSession;
use openmirror_core::trust::{Endpoint, InMemoryTrustStore};
use openmirror_core::wire::{
    decode_control, encode_control, ControlEvent, Frame, FrameKind, NavAction,
};
use openmirror_desktop::host::{HostSession, HostStatus, Link};
use openmirror_desktop::link::TcpLink;

const NOW: u64 = 1_700_000_000;

#[test]
fn tcp_loopback_carries_encrypted_notification_and_keeps_notifications_control() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut session = HostSession::new(
        KeyPair::generate(),
        Box::new(InMemoryTrustStore::new()),
        Endpoint {
            address: "127.0.0.1".into(),
            port,
        },
        NOW,
    )
    .unwrap();
    let client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let (server, _) = listener.accept().unwrap();
    session.attach_link(Box::new(TcpLink::new(server).unwrap()));
    let mut client_link = TcpLink::new(client).unwrap();

    let companion_id = KeyPair::generate();
    let mut companion =
        PairingCompanion::new(companion_id, session.qr_payload().clone(), NOW).unwrap();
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
    let capability_frame = client_link
        .recv_frame(Duration::from_millis(500))
        .unwrap()
        .expect("host capability");
    assert_eq!(capability_frame.kind, FrameKind::Capability);
    let mut encrypted = EncryptedSession::new(companion.session_keys().unwrap(), Role::Companion);
    encrypted.open(&capability_frame).unwrap();
    assert_eq!(session.snapshot().status, HostStatus::Connected);

    let notification = NotificationPayload {
        version: 1,
        app_label: "Messages".into(),
        title: "Alex".into(),
        text: "Dinner at 7?".into(),
    };
    let payload = encode_notification(&notification).unwrap();
    let sealed_notification = encrypted
        .seal(&Frame {
            kind: FrameKind::Notification,
            payload: payload.clone(),
        })
        .unwrap();
    assert!(
        !sealed_notification
            .payload
            .windows(payload.len())
            .any(|window| window == payload.as_slice()),
        "notification plaintext leaked onto TCP loopback"
    );
    client_link.send_frame(&sealed_notification).unwrap();
    session.poll(NOW + 1, Duration::from_millis(50));

    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Connected);
    assert_eq!(snapshot.notifications.len(), 1);
    assert_eq!(snapshot.notifications[0].app_label, "Messages");
    assert_eq!(snapshot.notifications[0].title, "Alex");
    assert_eq!(snapshot.notifications[0].text, "Dinner at 7?");

    // The phone-shade Notifications control stays a separate Host -> Companion control.
    let control = ControlEvent::Nav(NavAction::Notifications);
    session.send_control(control.clone(), NOW + 2).unwrap();
    let control_frame = client_link
        .recv_frame(Duration::from_millis(500))
        .unwrap()
        .expect("host Notifications control");
    assert_eq!(control_frame.kind, FrameKind::Control);
    assert!(
        !control_frame
            .payload
            .windows(encode_control(&control).unwrap().len())
            .any(|window| window == encode_control(&control).unwrap().as_slice()),
        "control plaintext leaked onto TCP loopback"
    );
    assert_eq!(
        decode_control(&encrypted.open(&control_frame).unwrap().payload).unwrap(),
        control
    );
    assert_eq!(session.snapshot().notifications.len(), 1);
}
