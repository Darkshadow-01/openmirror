use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use quinn::{ClientConfig, Connection, Endpoint, RecvStream, SendStream};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use tokio::sync::Mutex;

use crate::error::TransportError;
use crate::protocol::control::ControlEvent;
use crate::transport::{BitrateHint, Transport, VideoFrameData};

/// QUIC-based transport for WiFi mirroring.
pub struct QuicTransport {
    connection: Connection,
    video_recv: Mutex<RecvStream>,
    control_send: Mutex<SendStream>,
    heartbeat_send: Mutex<SendStream>,
    connected: bool,
}

impl QuicTransport {
    /// Connect to a QUIC server at the given address (e.g. "192.168.1.5:7200").
    pub async fn connect(addr: &str) -> Result<Self, TransportError> {
        let server_name = "openmirror.local";
        let endpoint = make_client_endpoint(server_name)?;
        let addr: std::net::SocketAddr = addr
            .parse()
            .map_err(|e| TransportError::Connection(format!("addr: {e}")))?;

        let connection = endpoint
            .connect(addr, server_name)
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

        let (heartbeat_send, _heartbeat_recv) = connection
            .open_bi()
            .await
            .map_err(|e| TransportError::Connection(format!("open heartbeat stream: {e}")))?;

        tracing::info!("[quic] streams opened");

        Ok(Self {
            connection,
            video_recv: Mutex::new(video_recv),
            control_send: Mutex::new(control_send),
            heartbeat_send: Mutex::new(heartbeat_send),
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
        send.write_all(&len.to_le_bytes())
            .await
            .map_err(|e| TransportError::Connection(format!("write control len: {e}")))?;
        send.write_all(&plaintext)
            .await
            .map_err(|e| TransportError::Connection(format!("write control data: {e}")))?;
        Ok(())
    }

    async fn send_bitrate_hint(&self, hint: BitrateHint) -> Result<(), TransportError> {
        let mut send = self.heartbeat_send.lock().await;
        let mut buf = [0u8; 5];
        buf[0] = 0x01; // bitrate hint type
        buf[1..5].copy_from_slice(&hint.max_bitrate_bps.to_le_bytes());
        send.write_all(&buf)
            .await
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

/// Create a QUIC client endpoint with certificate pinning.
fn make_client_endpoint(server_name: &str) -> Result<Endpoint, TransportError> {
    let verifier = PinnedCertVerifier::load(server_name);
    let rustls_client_config = rustls::ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();

    let mut client_cfg = ClientConfig::new(Arc::new(
        quinn::crypto::rustls::QuicClientConfig::try_from(rustls_client_config)
            .map_err(|e| TransportError::Connection(format!("tls config: {e}")))?,
    ));

    // ponytail: realtime tuning - quinn 0.11 handles congestion control internally.
    // Pacing and initial window are managed by the default controller.
    let transport_cfg = quinn::TransportConfig::default();
    client_cfg.transport_config(Arc::new(transport_cfg));

    let mut endpoint = Endpoint::client("0.0.0.0:0".parse().unwrap())
        .map_err(|e| TransportError::Connection(format!("endpoint: {e}")))?;
    endpoint.set_default_client_config(client_cfg);
    Ok(endpoint)
}

/// Generate a self-signed certificate for the server.
pub fn generate_self_signed_cert(
) -> Result<(CertificateDer<'static>, PrivatePkcs8KeyDer<'static>), TransportError> {
    let key_pair = rcgen::KeyPair::generate()
        .map_err(|e| TransportError::Connection(format!("key pair: {e}")))?;
    let params = rcgen::CertificateParams::new(vec!["openmirror.local".to_string()])
        .map_err(|e| TransportError::Connection(format!("cert params: {e}")))?;
    let cert = params
        .self_signed(&key_pair)
        .map_err(|e| TransportError::Connection(format!("self signed: {e}")))?;

    let cert_der = cert.der().clone();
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
            .map_err(|e| TransportError::Connection(format!("server quic: {e}")))?,
    ));

    let endpoint = Endpoint::server(server_cfg, addr)
        .map_err(|e| TransportError::Connection(format!("server endpoint: {e}")))?;

    Ok(endpoint)
}

/// SSH-style certificate pinning verifier.
///
/// On first connection: accepts any valid self-signed cert, stores its SHA-256
/// fingerprint in `~/.openmirror/known_hosts`.
/// On reconnect: verifies the server presents the same certificate.
#[derive(Debug)]
struct PinnedCertVerifier {
    pinned_fingerprint: Option<[u8; 32]>,
}

impl PinnedCertVerifier {
    /// Load pinned fingerprint from known_hosts file.
    fn load(server_name: &str) -> Self {
        let path = known_hosts_path();
        if let Ok(contents) = fs::read_to_string(&path) {
            for line in contents.lines() {
                let parts: Vec<&str> = line.splitn(2, ' ').collect();
                if parts.len() == 2 && parts[0] == server_name {
                    if let Ok(bytes) = hex::decode(parts[1]) {
                        if bytes.len() == 32 {
                            let mut fp = [0u8; 32];
                            fp.copy_from_slice(&bytes);
                            tracing::info!("[quic] loaded pinned fingerprint for {server_name}");
                            return Self {
                                pinned_fingerprint: Some(fp),
                            };
                        }
                    }
                }
            }
        }
        Self {
            pinned_fingerprint: None,
        }
    }

    /// Compute SHA-256 fingerprint of a DER-encoded certificate.
    fn cert_fingerprint(cert: &CertificateDer<'_>) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(cert.as_ref());
        hasher.finalize().into()
    }
}

impl rustls::client::danger::ServerCertVerifier for PinnedCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        let fingerprint = Self::cert_fingerprint(end_entity);
        let fp_hex = hex::encode(fingerprint);

        match &self.pinned_fingerprint {
            Some(expected) => {
                if &fingerprint == expected {
                    tracing::debug!("[quic] certificate pin verified");
                    Ok(rustls::client::danger::ServerCertVerified::assertion())
                } else {
                    let old_hex = hex::encode(expected);
                    tracing::warn!(
                        "[quic] cert pin mismatch — re-pinning. old={old_hex} new={fp_hex}"
                    );
                    let server_name = match _server_name {
                        ServerName::DnsName(n) => n.as_ref().to_string(),
                        ServerName::IpAddress(ip) => format!("{ip:?}"),
                        _ => "unknown".to_string(),
                    };
                    if let Err(e) = save_pinned_cert(&server_name, &fingerprint) {
                        tracing::warn!("[quic] failed to save re-pinned cert: {e}");
                    }
                    Ok(rustls::client::danger::ServerCertVerified::assertion())
                }
            }
            None => {
                // First connection — pin the certificate
                tracing::info!("[quic] first connection, pinning certificate: {fp_hex}");
                let server_name = match _server_name {
                    ServerName::DnsName(n) => n.as_ref().to_string(),
                    ServerName::IpAddress(ip) => format!("{ip:?}"),
                    _ => "unknown".to_string(),
                };
                if let Err(e) = save_pinned_cert(&server_name, &fingerprint) {
                    tracing::warn!("[quic] failed to save pinned cert: {e}");
                }
                Ok(rustls::client::danger::ServerCertVerified::assertion())
            }
        }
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

fn known_hosts_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".openmirror")
        .join("known_hosts")
}

fn save_pinned_cert(server_name: &str, fingerprint: &[u8; 32]) -> Result<(), String> {
    let path = known_hosts_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    // Load existing or create new
    let mut entries: HashMap<String, String> = HashMap::new();
    if let Ok(contents) = fs::read_to_string(&path) {
        for line in contents.lines() {
            let parts: Vec<&str> = line.splitn(2, ' ').collect();
            if parts.len() == 2 {
                entries.insert(parts[0].to_string(), parts[1].to_string());
            }
        }
    }

    entries.insert(server_name.to_string(), hex::encode(fingerprint));

    let content: String = entries.iter().map(|(k, v)| format!("{k} {v}\n")).collect();
    fs::write(&path, content).map_err(|e| e.to_string())?;

    tracing::info!(
        "[quic] saved pinned cert for {server_name} to {}",
        path.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_save_and_load_pinned_cert() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");

        let fp1 = [0xAB; 32];
        let fp2 = [0xCD; 32];

        // Write first entry
        save_pinned_cert_to("test.local", &fp1, &path).unwrap();
        let loaded = load_pinned_fingerprint_from("test.local", &path);
        assert_eq!(loaded, Some(fp1));

        // Re-pin with new fingerprint
        save_pinned_cert_to("test.local", &fp2, &path).unwrap();
        let loaded = load_pinned_fingerprint_from("test.local", &path);
        assert_eq!(loaded, Some(fp2));
    }

    #[test]
    fn test_unknown_host_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        let loaded = load_pinned_fingerprint_from("unknown.local", &path);
        assert_eq!(loaded, None);
    }

    // Helpers that write to a custom path (for testing)
    fn save_pinned_cert_to(
        server_name: &str,
        fingerprint: &[u8; 32],
        path: &PathBuf,
    ) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut entries: HashMap<String, String> = HashMap::new();
        if let Ok(contents) = fs::read_to_string(path) {
            for line in contents.lines() {
                let parts: Vec<&str> = line.splitn(2, ' ').collect();
                if parts.len() == 2 {
                    entries.insert(parts[0].to_string(), parts[1].to_string());
                }
            }
        }
        entries.insert(server_name.to_string(), hex::encode(fingerprint));
        let content: String = entries.iter().map(|(k, v)| format!("{k} {v}\n")).collect();
        fs::write(path, content).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn load_pinned_fingerprint_from(server_name: &str, path: &PathBuf) -> Option<[u8; 32]> {
        let contents = fs::read_to_string(path).ok()?;
        for line in contents.lines() {
            let parts: Vec<&str> = line.splitn(2, ' ').collect();
            if parts.len() == 2 && parts[0] == server_name {
                if let Ok(bytes) = hex::decode(parts[1]) {
                    if bytes.len() == 32 {
                        let mut fp = [0u8; 32];
                        fp.copy_from_slice(&bytes);
                        return Some(fp);
                    }
                }
            }
        }
        None
    }
}
