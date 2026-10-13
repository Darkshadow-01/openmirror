use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use quinn::{ClientConfig, Connection, Endpoint, RecvStream, SendStream};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

use crate::crypto::fingerprint::{compute_combined_fingerprint, fingerprint_to_sas_string};
use crate::crypto::kdf::derive_session_keys;
use crate::crypto::kex::compute_shared_secret;
use crate::crypto::keypair::PublicKey;
use crate::error::{ProtocolError, TransportError};
use crate::protocol::control::ControlEvent;
use crate::protocol::frame_codec::FrameDecoder;
use crate::protocol::replay_guard::ReplayGuard;
use crate::transport::common::{decrypt_video_frame, PUBKEY_LEN};
use crate::transport::key_state::KeyState;
use crate::transport::{BitrateHint, Transport, VideoFrameData};

/// QUIC-based transport for WiFi mirroring.
pub struct QuicTransport {
    connection: Connection,
    video_recv: Mutex<RecvStream>,
    video_decoder: Mutex<FrameDecoder>,
    control_send: Mutex<SendStream>,
    heartbeat_send: Mutex<SendStream>,
    connected: Arc<AtomicBool>,
    #[allow(dead_code)] // used via Arc in PinnedCertVerifier
    server_fingerprint: Arc<std::sync::Mutex<Option<[u8; 32]>>>,
    key_state: Arc<Mutex<KeyState>>,
    control_seq: AtomicU64,
    replay_guard: ReplayGuard,
    sas: String,
    peer_pubkey: [u8; PUBKEY_LEN],
}

impl QuicTransport {
    /// Connect to a QUIC server at the given address (e.g. "192.168.1.5:7200").
    /// Performs X25519 E2E handshake after QUIC connection.
    pub async fn connect(addr: &str) -> Result<Self, TransportError> {
        let server_name = "openmirror.local";
        let fingerprint = Arc::new(std::sync::Mutex::new(None));
        let endpoint = make_client_endpoint(server_name, fingerprint.clone())?;
        let addr: std::net::SocketAddr = addr
            .parse()
            .map_err(|e| TransportError::Connection(format!("addr: {e}")))?;

        let connection = endpoint
            .connect(addr, server_name)
            .map_err(|e| TransportError::Connection(format!("connect: {e}")))?
            .await
            .map_err(|e| TransportError::Connection(format!("handshake: {e}")))?;

        tracing::info!("[quic] connected to {addr}");

        // Stream order must match companion APK:
        //   uni #1 = control (desktop→device, write-only)
        //   bi #1  = handshake (X25519 key exchange)
        //   bi #2  = heartbeat (bitrate hints)
        //   uni (server→device) = video — accepted separately

        // Accept server's video stream (device→desktop)
        let video_recv = connection
            .accept_uni()
            .await
            .map_err(|e| TransportError::Connection(format!("accept video stream: {e}")))?;

        // Open control stream (desktop→device, write-only)
        let control_send = connection
            .open_uni()
            .await
            .map_err(|e| TransportError::Connection(format!("open control stream: {e}")))?;

        // Open bi #1 for E2E handshake
        let (mut handshake_send, mut handshake_recv) = connection
            .open_bi()
            .await
            .map_err(|e| TransportError::Connection(format!("open handshake stream: {e}")))?;

        tracing::info!("[quic] streams opened, starting E2E handshake");

        // E2E handshake: exchange X25519 public keys on bi #1
        let local_kp = crate::crypto::keystore::IdentityStore::new()
            .map_err(|_| TransportError::Connection("failed to open keychain".into()))?
            .load_or_generate()
            .map_err(|_| TransportError::Connection("failed to load identity key".into()))?;
        let local_pub = local_kp.public().as_bytes().to_vec();

        // Send: [4B LE len=32][32B pubkey]
        handshake_send
            .write_all(&(PUBKEY_LEN as u32).to_le_bytes())
            .await
            .map_err(|e| TransportError::Connection(format!("handshake send len: {e}")))?;
        handshake_send
            .write_all(&local_pub)
            .await
            .map_err(|e| TransportError::Connection(format!("handshake send pubkey: {e}")))?;
        handshake_send
            .flush()
            .await
            .map_err(|e| TransportError::Connection(format!("handshake flush: {e}")))?;

        tracing::info!("[quic] sent local pubkey, waiting for server pubkey");

        // Read: [4B LE len=32][32B pubkey]
        let mut len_buf = [0u8; 4];
        handshake_recv
            .read_exact(&mut len_buf)
            .await
            .map_err(|e| TransportError::Connection(format!("handshake read len: {e}")))?;
        let peer_len = u32::from_le_bytes(len_buf) as usize;
        if peer_len != PUBKEY_LEN {
            return Err(TransportError::Protocol(ProtocolError::InvalidFrame(
                format!("unexpected pubkey len: {peer_len}"),
            )));
        }
        let mut peer_pub = [0u8; PUBKEY_LEN];
        handshake_recv
            .read_exact(&mut peer_pub)
            .await
            .map_err(|e| TransportError::Connection(format!("handshake read pubkey: {e}")))?;

        tracing::info!("[quic] received server pubkey");

        // Derive session keys via ECDH + HKDF
        let remote_pubkey = PublicKey::from_slice(&peer_pub).map_err(TransportError::Crypto)?;
        let shared = compute_shared_secret(local_kp.private(), &remote_pubkey)
            .map_err(TransportError::Crypto)?;
        let (d2s, s2d) = derive_session_keys(&shared).map_err(TransportError::Crypto)?;

        // Compute SAS fingerprint
        let local_pubkey = local_kp.public();
        let combined_fp = compute_combined_fingerprint(&local_pubkey, &remote_pubkey);
        let sas = fingerprint_to_sas_string(&combined_fp);
        tracing::info!(sas, "[quic] E2E handshake complete");

        // Open bi #2 for heartbeat (bitrate hints)
        let (heartbeat_send, _heartbeat_recv) = connection
            .open_bi()
            .await
            .map_err(|e| TransportError::Connection(format!("open heartbeat stream: {e}")))?;

        let key_state = Arc::new(Mutex::new(
            KeyState::from_derived(shared, d2s, s2d).map_err(TransportError::Crypto)?,
        ));

        let transport = Self {
            connection,
            video_recv: Mutex::new(video_recv),
            video_decoder: Mutex::new(FrameDecoder::new()),
            control_send: Mutex::new(control_send),
            heartbeat_send: Mutex::new(heartbeat_send),
            connected: Arc::new(AtomicBool::new(true)),
            server_fingerprint: fingerprint,
            key_state,
            control_seq: AtomicU64::new(0),
            replay_guard: ReplayGuard::new(),
            sas,
            peer_pubkey: peer_pub,
        };

        // Monitor connection liveness in background
        let conn = transport.connection.clone();
        let connected_flag = transport.connected.clone();
        tokio::spawn(async move {
            conn.closed().await;
            connected_flag.store(false, Ordering::Relaxed);
            tracing::warn!("[quic] connection closed — transport marked disconnected");
        });

        // G1: announce the desktop display name ("in use by …") — takes the
        // first seq from the shared control-stream counter.
        {
            let seq = transport.control_seq.fetch_add(1, Ordering::Relaxed);
            let mut send = transport.control_send.lock().await;
            crate::transport::common::send_session_info(&mut *send, &transport.key_state, seq)
                .await?;
        }

        Ok(transport)
    }

    /// Get the SAS fingerprint string from the E2E handshake.
    pub fn sas(&self) -> &str {
        &self.sas
    }

    async fn send_control_inner(&self, event: &ControlEvent) -> Result<(), TransportError> {
        let mut send = self.control_send.lock().await;
        let seq = self.control_seq.fetch_add(1, Ordering::Relaxed);
        crate::transport::common::send_control_frame(&mut *send, event, &self.key_state, seq).await
    }

    async fn do_rekey(&self) -> Result<(), TransportError> {
        let rekey_event = {
            let mut ks = self.key_state.lock().await;
            ks.prepare_rekey().map_err(TransportError::Crypto)?
        };
        let new_epoch = match &rekey_event {
            ControlEvent::Rekey(r) => r.new_epoch,
            _ => unreachable!(),
        };
        self.send_control_inner(&rekey_event).await?;
        self.key_state
            .lock()
            .await
            .install_rekey(new_epoch)
            .map_err(TransportError::Crypto)?;
        Ok(())
    }
}

#[async_trait::async_trait]
impl Transport for QuicTransport {
    async fn read_video_frame(&mut self) -> Result<VideoFrameData, TransportError> {
        let mut recv = self.video_recv.lock().await;

        loop {
            {
                let mut decoder = self.video_decoder.lock().await;
                if let Some(frame) = decoder.try_decode().map_err(|e| {
                    TransportError::Protocol(ProtocolError::InvalidFrame(e.to_string()))
                })? {
                    let (epoch, rx_key) = {
                        let ks = self.key_state.lock().await;
                        (ks.epoch, ks.rx_keys.current.clone())
                    };
                    return decrypt_video_frame(&frame, &rx_key, epoch, &mut self.replay_guard);
                }
            }

            let mut chunk = [0u8; 8192];
            // No read timeout here — same contract as encrypted_stream.rs:
            // MediaProjection is silent on a static screen; only EOF/Err are
            // transport death. Silence is surfaced by the UI stall overlay.
            match recv.read(&mut chunk).await {
                Ok(Some(n)) => {
                    let mut decoder = self.video_decoder.lock().await;
                    decoder.feed(&chunk[..n]);
                }
                Ok(None) => {
                    return Err(TransportError::Connection("connection closed".into()));
                }
                Err(e) => {
                    return Err(TransportError::Connection(format!("read video data: {e}")));
                }
            }
        }
    }

    async fn send_control(&self, event: &ControlEvent) -> Result<(), TransportError> {
        self.send_control_inner(event).await?;
        let should_rekey = {
            let ks = self.key_state.lock().await;
            ks.rekeying
        };
        if should_rekey {
            self.do_rekey().await?;
        }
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

    async fn handshake(&mut self) -> Result<(), TransportError> {
        // QUIC transport performs E2E handshake during connect()
        Ok(())
    }

    async fn heartbeat(&mut self) -> Result<(), TransportError> {
        // No explicit heartbeat required over QUIC (TCP/TLS keepalives handle it)
        Ok(())
    }

    fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }

    fn disconnect(&mut self) {
        self.connected.store(false, Ordering::Relaxed);
        self.connection.close(0u32.into(), b"disconnect");
    }

    fn peer_pubkey(&self) -> Option<[u8; 32]> {
        Some(self.peer_pubkey)
    }
}

/// Create a QUIC client endpoint with certificate pinning.
fn make_client_endpoint(
    server_name: &str,
    fingerprint_storage: Arc<std::sync::Mutex<Option<[u8; 32]>>>,
) -> Result<Endpoint, TransportError> {
    let verifier = PinnedCertVerifier::load(server_name, fingerprint_storage);
    // rustls can't auto-select: the graph unifies `ring` (quinn) and
    // `aws-lc-rs` (idevice), so builder() panics — install the
    // workspace-intended ring provider if none is installed yet (if
    // idevice installed aws-lc-rs first, that's fine: the custom
    // verifier above uses ring's algorithms explicitly).
    let _ = rustls::crypto::ring::default_provider().install_default();
    let rustls_client_config = rustls::ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();

    let client_cfg = ClientConfig::new(Arc::new(
        quinn::crypto::rustls::QuicClientConfig::try_from(rustls_client_config)
            .map_err(|e| TransportError::Connection(format!("tls config: {e}")))?,
    ));

    // Bind to 0.0.0.0 for connection migration (WiFi roaming).
    // USB tunnel uses ADB port forwarding, so 0.0.0.0 is safe there too.
    let mut endpoint = Endpoint::client("0.0.0.0:0".parse().unwrap())
        .map_err(|e| TransportError::Connection(format!("endpoint: {e}")))?;
    endpoint.set_default_client_config(client_cfg);
    Ok(endpoint)
}

/// SSH-style certificate pinning verifier.
///
/// On first connection: accepts any valid self-signed cert, stores its SHA-256
/// fingerprint in `~/.openmirror/known_hosts`.
/// On reconnect: verifies the server presents the same certificate.
#[derive(Debug)]
struct PinnedCertVerifier {
    server_name: String,
    pinned_fingerprint: Option<[u8; 32]>,
    fingerprint_storage: Arc<std::sync::Mutex<Option<[u8; 32]>>>,
}

impl PinnedCertVerifier {
    /// Load pinned fingerprint from known_hosts file.
    fn load(
        server_name: &str,
        fingerprint_storage: Arc<std::sync::Mutex<Option<[u8; 32]>>>,
    ) -> Self {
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
                                server_name: server_name.to_string(),
                                pinned_fingerprint: Some(fp),
                                fingerprint_storage,
                            };
                        }
                    }
                }
            }
        }
        Self {
            server_name: server_name.to_string(),
            pinned_fingerprint: None,
            fingerprint_storage,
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
        server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        // Verify server name matches expected hostname
        let actual_name = match server_name {
            ServerName::DnsName(n) => n.as_ref().to_string(),
            ServerName::IpAddress(ip) => format!("{:?}", ip),
            _ => "unknown".to_string(),
        };
        if actual_name != self.server_name {
            tracing::error!(
                "[quic] SECURITY: server name mismatch — expected '{}', got '{}'",
                self.server_name,
                actual_name
            );
            return Err(rustls::Error::General(format!(
                "Server name mismatch: expected '{}', got '{}'",
                self.server_name, actual_name
            )));
        }

        let fingerprint = Self::cert_fingerprint(end_entity);
        *self
            .fingerprint_storage
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(fingerprint);
        let fp_hex = hex::encode(fingerprint);

        match &self.pinned_fingerprint {
            Some(expected) => {
                if &fingerprint == expected {
                    tracing::debug!("[quic] certificate pin verified");
                    Ok(rustls::client::danger::ServerCertVerified::assertion())
                } else {
                    let old_hex = hex::encode(expected);
                    tracing::error!(
                        "[quic] SECURITY: cert pin mismatch — rejecting connection. \
                         old={old_hex} new={fp_hex}. \
                         Remove ~/.openmirror/known_hosts to reset, or reconnect after confirming the new fingerprint."
                    );
                    Err(rustls::Error::General(format!(
                        "Certificate pin mismatch: expected {old_hex}, got {fp_hex}. \
                         This could indicate a MITM attack. Remove ~/.openmirror/known_hosts to reset."
                    )))
                }
            }
            None => {
                // First connection — pin the certificate
                tracing::info!("[quic] first connection, pinning certificate: {fp_hex}");
                if let Err(e) = save_pinned_cert(&self.server_name, &fingerprint) {
                    tracing::warn!("[quic] failed to save pinned cert: {e}");
                }
                Ok(rustls::client::danger::ServerCertVerified::assertion())
            }
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        let alg = &rustls::crypto::ring::default_provider().signature_verification_algorithms;
        rustls::crypto::verify_tls12_signature(message, cert, dss, alg)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        let alg = &rustls::crypto::ring::default_provider().signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(message, cert, dss, alg)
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

    // Restrict permissions: 0600 for file, 0700 for directory
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        if let Some(parent) = path.parent() {
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }

    tracing::info!(
        "[quic] saved pinned cert for {server_name} to {}",
        path.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: `rustls::ClientConfig::builder()` inside
    /// `make_client_endpoint` panics ("Could not automatically determine the
    /// process-level CryptoProvider") unless a provider is installed first —
    /// the workspace graph unifies both `ring` (quinn) and `aws-lc-rs`
    /// (idevice). Async only because `quinn::Endpoint::client` needs a Tokio
    /// runtime handle; it binds 0.0.0.0:0 and never dials.
    #[tokio::test]
    async fn make_client_endpoint_builds_without_provider_panic() {
        let endpoint = make_client_endpoint("localhost", Arc::new(std::sync::Mutex::new(None)));
        assert!(
            endpoint.is_ok(),
            "endpoint construction failed: {:?}",
            endpoint.err()
        );
    }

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
