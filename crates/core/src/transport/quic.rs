use std::sync::Arc;

use quinn::{ClientConfig, Endpoint, Connection, SendStream, RecvStream};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use tokio::sync::Mutex;

use crate::error::TransportError;
use crate::protocol::control::ControlEvent;
use crate::transport::{Transport, VideoFrameData, BitrateHint};

/// QUIC-based transport for WiFi mirroring.
pub struct QuicTransport {
    connection: Connection,
    video_recv: Mutex<RecvStream>,
    control_send: Mutex<SendStream>,
    heartbeat_send: Mutex<SendStream>,
    heartbeat_recv: Mutex<RecvStream>,
    connected: bool,
}

impl QuicTransport {
    /// Connect to a QUIC server at the given address (e.g. "192.168.1.5:7200").
    pub async fn connect(addr: &str) -> Result<Self, TransportError> {
        let endpoint = make_client_endpoint()?;
        let addr: std::net::SocketAddr = addr.parse()
            .map_err(|e| TransportError::Connection(format!("addr: {e}")))?;

        let server_name = "openmirror.local";
        let connection = endpoint.connect(addr, server_name)
            .map_err(|e| TransportError::Connection(format!("connect: {e}")))?
            .await
            .map_err(|e| TransportError::Connection(format!("handshake: {e}")))?;

        tracing::info!("[quic] connected to {addr}");

        // Client accepts server's video stream (device→desktop)
        let video_recv = connection
            .accept_uni()
            .await
            .map_err(|e| TransportError::Connection(format!("accept video stream: {e}")))?;

        // Client opens control stream (desktop→device)
        let control_send = connection
            .open_uni()
            .await
            .map_err(|e| TransportError::Connection(format!("open control stream: {e}")))?;

        let (heartbeat_send, heartbeat_recv) = connection
            .open_bi()
            .await
            .map_err(|e| TransportError::Connection(format!("open heartbeat stream: {e}")))?;

        tracing::info!("[quic] streams opened");

        Ok(Self {
            connection,
            video_recv: Mutex::new(video_recv),
            control_send: Mutex::new(control_send),
            heartbeat_send: Mutex::new(heartbeat_send),
            heartbeat_recv: Mutex::new(heartbeat_recv),
            connected: true,
        })
    }
}

#[async_trait::async_trait]
impl Transport for QuicTransport {
    async fn read_video_frame(&mut self) -> Result<VideoFrameData, TransportError> {
        let mut recv = self.video_recv.lock().await;

        // Read frame header: [4B LE total_len][4B LE seq][8B LE timestamp]
        //                    [4B LE width][4B LE height][1B is_keyframe][4B LE nal_len]
        let mut header = [0u8; 29];
        recv.read_exact(&mut header)
            .await
            .map_err(|e| TransportError::Connection(format!("read frame header: {e}")))?;

        let total_len = u32::from_le_bytes(header[0..4].try_into().unwrap()) as usize;
        let seq = u64::from_le_bytes(header[4..12].try_into().unwrap());
        let timestamp_us = u64::from_le_bytes(header[12..20].try_into().unwrap());
        let width = u32::from_le_bytes(header[20..24].try_into().unwrap());
        let height = u32::from_le_bytes(header[24..28].try_into().unwrap());
        let is_keyframe = header[28] != 0;

        let nal_len = total_len - 29;
        let mut nal_data = vec![0u8; nal_len];
        recv.read_exact(&mut nal_data)
            .await
            .map_err(|e| TransportError::Connection(format!("read frame data: {e}")))?;

        Ok((seq, timestamp_us, width, height, is_keyframe, nal_data))
    }

    async fn send_control(&self, event: &ControlEvent) -> Result<(), TransportError> {
        let mut send = self.control_send.lock().await;
        let plaintext = bincode::serialize(event)
            .map_err(|e| TransportError::Connection(format!("serialize control: {e}")))?;

        let len = plaintext.len() as u32;
        send.write_all(&len.to_le_bytes()).await
            .map_err(|e| TransportError::Connection(format!("write control len: {e}")))?;
        send.write_all(&plaintext).await
            .map_err(|e| TransportError::Connection(format!("write control data: {e}")))?;
        Ok(())
    }

    async fn send_bitrate_hint(&self, hint: BitrateHint) -> Result<(), TransportError> {
        let mut send = self.heartbeat_send.lock().await;
        let mut buf = [0u8; 5];
        buf[0] = 0x01; // bitrate hint type
        buf[1..5].copy_from_slice(&hint.max_bitrate_bps.to_le_bytes());
        send.write_all(&buf).await
            .map_err(|e| TransportError::Connection(format!("write bitrate hint: {e}")))?;
        Ok(())
    }

    fn is_connected(&self) -> bool {
        self.connected
    }

    fn disconnect(&mut self) {
        self.connected = false;
        self.connection.close(0u32.into(), b"disconnect");
    }
}

/// Create a QUIC client endpoint (self-signed, no cert verification).
fn make_client_endpoint() -> Result<Endpoint, TransportError> {
    let rustls_client_config = rustls::ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(SkipVerify))
        .with_no_client_auth();

    let client_cfg = ClientConfig::new(Arc::new(
        quinn::crypto::rustls::QuicClientConfig::try_from(rustls_client_config)
            .map_err(|e| TransportError::Connection(format!("tls config: {e}")))?
    ));

    let mut endpoint = Endpoint::client("0.0.0.0:0".parse().unwrap())
        .map_err(|e| TransportError::Connection(format!("endpoint: {e}")))?;
    endpoint.set_default_client_config(client_cfg);
    Ok(endpoint)
}

/// Generate a self-signed certificate for the server.
pub fn generate_self_signed_cert() -> Result<(CertificateDer<'static>, PrivatePkcs8KeyDer<'static>), TransportError> {
    let key_pair = rcgen::KeyPair::generate()
        .map_err(|e| TransportError::Connection(format!("key pair: {e}")))?;
    let params = rcgen::CertificateParams::new(vec!["openmirror.local".to_string()])
        .map_err(|e| TransportError::Connection(format!("cert params: {e}")))?;
    let cert = params
        .self_signed(&key_pair)
        .map_err(|e| TransportError::Connection(format!("self signed: {e}")))?;

    let cert_der = CertificateDer::from(cert.der().clone());
    let key_der = PrivatePkcs8KeyDer::from(key_pair.serialize_der());

    Ok((cert_der, key_der))
}

/// Create a QUIC server endpoint.
pub fn make_server_endpoint(
    cert_der: CertificateDer<'static>,
    key_der: PrivatePkcs8KeyDer<'static>,
    addr: std::net::SocketAddr,
) -> Result<Endpoint, TransportError> {
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(key_der);
    let server_cfg = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![cert_der], key)
        .map_err(|e| TransportError::Connection(format!("server tls: {e}")))?;

    let server_cfg = quinn::ServerConfig::with_crypto(Arc::new(
        quinn::crypto::rustls::QuicServerConfig::try_from(server_cfg)
            .map_err(|e| TransportError::Connection(format!("server quic: {e}")))?
    ));

    let endpoint = Endpoint::server(server_cfg, addr)
        .map_err(|e| TransportError::Connection(format!("server endpoint: {e}")))?;

    Ok(endpoint)
}

/// Certificate verifier that skips verification (self-signed certs).
#[derive(Debug)]
struct SkipVerify;

impl rustls::client::danger::ServerCertVerifier for SkipVerify {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}
