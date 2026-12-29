// Phase 2g (#69): loopback QUIC fake-device harness + fault injection.
//
// The device side is the real `QuicServer`; the desktop side is the real
// `QuicTransport`. Faults are injected outside the protocol code:
//   - packet loss: a loopback UDP relay that drops every Nth datagram
//   - unplug: abrupt QUIC connection close mid-stream
//   - hostile sizes: public sends + framing decoders fail closed

use std::net::SocketAddr;
use std::time::Duration;

use openmirror_core::crypto::keypair::KeyPair;
use openmirror_core::error::ProtocolError;
use openmirror_core::protocol::continuity::*;
use openmirror_core::transport::file_transfer::{FileTransferReceiver, FILE_TRANSFER_MAX_BYTES};
use openmirror_core::transport::quic::framing::{
    EnvelopeDecoder, PlainFrameDecoder, MAX_ENVELOPE_BYTES,
};
use openmirror_core::transport::quic::{
    connect, IncomingFrame, QuicConfig, QuicServer, QuicTransport, QuicVideoFrame,
};
use openmirror_core::transport::{BitrateHint, Transport};
use tokio::net::UdpSocket;
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(10);

struct LossyRelay {
    addr: SocketAddr,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for LossyRelay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn spawn_lossy_relay(server_addr: SocketAddr, drop_every: u32) -> LossyRelay {
    let socket = UdpSocket::bind("127.0.0.1:0").await.expect("relay bind");
    let addr = socket.local_addr().expect("relay addr");
    let task = tokio::spawn(async move {
        let mut buf = [0u8; 65_535];
        let mut client: Option<SocketAddr> = None;
        let mut datagrams = 0u32;
        loop {
            let Ok((n, from)) = socket.recv_from(&mut buf).await else {
                break;
            };
            datagrams += 1;
            if datagrams.is_multiple_of(drop_every) {
                continue; // simulated packet loss
            }
            if from == server_addr {
                if let Some(peer) = client {
                    let _ = socket.send_to(&buf[..n], peer).await;
                }
            } else {
                client = Some(from);
                let _ = socket.send_to(&buf[..n], server_addr).await;
            }
        }
    });
    LossyRelay { addr, task }
}

async fn pair_with(
    client_connect_addr: SocketAddr,
    server: QuicServer,
    client_identity: KeyPair,
    device_identity: KeyPair,
) -> (QuicTransport, QuicTransport) {
    let accept = tokio::spawn(async move { server.accept().await });
    let mut client_config = QuicConfig::new(client_identity, "desktop");
    client_config.expected_peer = Some(device_identity.public().0);
    let client = timeout(WAIT, connect(client_connect_addr, client_config))
        .await
        .expect("connect timed out")
        .expect("connect");
    let device = timeout(WAIT, accept)
        .await
        .expect("accept timed out")
        .expect("accept task")
        .expect("device accept");
    (client, device)
}

fn server_for(device_identity: &KeyPair, client_identity: &KeyPair) -> QuicServer {
    let mut config = QuicConfig::new(device_identity.clone(), "phone");
    config.expected_peer = Some(client_identity.public().0);
    QuicServer::bind("127.0.0.1:0".parse().unwrap(), config).expect("bind")
}

async fn next(transport: &mut QuicTransport) -> IncomingFrame {
    timeout(WAIT, transport.recv())
        .await
        .expect("recv timed out")
        .expect("recv")
}

#[tokio::test]
async fn loopback_survives_packet_loss_and_delivers_control_and_file_chunks() {
    let device_identity = KeyPair::generate();
    let client_identity = KeyPair::generate();
    let server = server_for(&device_identity, &client_identity);
    let server_addr = server.local_addr().unwrap();
    // Drop every 4th datagram in both directions; QUIC retransmits loss.
    let relay = spawn_lossy_relay(server_addr, 4).await;

    let (mut client, mut device) =
        pair_with(relay.addr, server, client_identity, device_identity).await;
    assert_eq!(client.sas(), device.sas());

    client
        .send_clipboard("through loss")
        .await
        .expect("clipboard");
    let frame = next(&mut device).await;
    assert_eq!(frame.stream_id, STREAM_ID_CLIPBOARD);
    assert_eq!(
        openmirror_core::protocol::control::parse_clipboard_event(&frame.payload).unwrap(),
        "through loss"
    );

    client.send_heartbeat().await.expect("heartbeat");
    let frame = next(&mut device).await;
    assert_eq!(frame.frame_type, FRAME_TYPE_HEARTBEAT);

    device
        .send_file_chunk(&FileChunk {
            transfer_id: 5,
            offset: 0,
            data: vec![7; 16 * 1024],
        })
        .await
        .expect("large chunk");
    let frame = next(&mut client).await;
    let chunk = FileChunk::decode(&frame.payload).expect("chunk decode");
    assert_eq!(chunk.data.len(), 16 * 1024);
    drop(relay);
}

#[tokio::test]
async fn unplug_during_mirror_ends_the_video_stream() {
    let device_identity = KeyPair::generate();
    let client_identity = KeyPair::generate();
    let server = server_for(&device_identity, &client_identity);
    let addr = server.local_addr().unwrap();
    let (mut client, mut device) = pair_with(addr, server, client_identity, device_identity).await;

    device
        .send_video(&QuicVideoFrame {
            seq: 1,
            timestamp_us: 10,
            codec: 0,
            is_keyframe: true,
            width: 2,
            height: 2,
            data: vec![1, 2, 3, 4],
        })
        .await
        .expect("send video");
    let frame = timeout(WAIT, client.read_video_frame())
        .await
        .expect("video timeout")
        .expect("video frame");
    assert_eq!(frame.0, 1);

    // Unplug: abrupt transport teardown while the mirror leg is active.
    device.disconnect();
    let ended = timeout(WAIT, client.recv())
        .await
        .expect("loss must surface without waiting for the idle timeout");
    assert!(ended.is_err(), "closed leg must fail recv, got {ended:?}");
    assert!(!client.is_connected());
}

#[tokio::test]
async fn oversized_and_malformed_payloads_fail_closed() {
    let device_identity = KeyPair::generate();
    let client_identity = KeyPair::generate();
    let server = server_for(&device_identity, &client_identity);
    let addr = server.local_addr().unwrap();
    let (client, _device) = pair_with(addr, server, client_identity, device_identity).await;

    // Clipboard over the Phase 2a UTF-8 byte cap is rejected locally.
    let too_much_clipboard =
        "a".repeat(openmirror_core::protocol::control::CLIPBOARD_TEXT_MAX_BYTES + 1);
    assert!(client.send_clipboard(&too_much_clipboard).await.is_err());

    // Oversized file chunk (> 256 KiB wire cap) is rejected before framing.
    assert!(client
        .send_file_chunk(&FileChunk {
            transfer_id: 1,
            offset: 0,
            data: vec![0; FILE_CHUNK_MAX_BYTES + 1],
        })
        .await
        .is_err());

    // Hostile audio / ABR inputs are bounded too.
    assert!(client
        .send_audio(&AudioFrame {
            seq: 0,
            timestamp_us: 0,
            sample_rate_hz: 48_000,
            channels: 1,
            opus: vec![0; AUDIO_OPUS_MAX_BYTES + 1],
        })
        .await
        .is_err());
    let _ = client
        .send_bitrate_hint(BitrateHint {
            max_bitrate_bps: u32::MAX,
        })
        .await;

    // Framing decoders reject hostile length prefixes before allocation.
    let mut envelopes = EnvelopeDecoder::new();
    envelopes.feed(&((MAX_ENVELOPE_BYTES as u32) + 1).to_le_bytes());
    assert!(matches!(
        envelopes.next_frame(),
        Err(ProtocolError::FrameTooLarge(_))
    ));
    let mut plain = PlainFrameDecoder::new();
    plain.feed(&((MAX_ENVELOPE_BYTES as u32) + 1).to_le_bytes());
    assert!(matches!(
        plain.next_frame(),
        Err(ProtocolError::FrameTooLarge(_))
    ));

    // Oversized file headers are rejected before touching the filesystem.
    let dir = tempfile::tempdir().unwrap();
    let header = FileTransferHeader {
        transfer_id: 3,
        file_name: "huge.bin".into(),
        total_size: FILE_TRANSFER_MAX_BYTES + 1,
        chunk_size: FILE_CHUNK_DEFAULT_BYTES as u32,
        resume_offset: 0,
        sha256: [0; FILE_SHA256_LEN],
    };
    assert!(FileTransferReceiver::start(&header, dir.path()).is_err());
    assert!(!dir.path().join("huge.bin.part").exists());
}
