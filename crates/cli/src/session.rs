// Detached session runtime shared by every CLI invocation.
//
// A separate process keeps one live encrypted transport (USB encrypted stream
// or LAN QUIC) alive across commands; the CLI talks to it over a private local
// socket. Input is encrypted by the core control path and is blocked until the
// user confirms the SAS.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use openmirror_core::crypto::keypair::{KeyPair, PublicKey};
use openmirror_core::crypto::keystore::IdentityStore;
use openmirror_core::discovery::pairing::{KeychainPeerPins, PairingSession, PeerPinStore};
use openmirror_core::discovery::{discovery_fingerprint, LanEndpoint, Platform};
use openmirror_core::error::TransportError;
use openmirror_core::protocol::control::{
    ControlEvent, DeviceControlAction as WireDeviceControlAction, DeviceControlEvent, KeyAction,
    KeyEvent, ScrollEvent, TouchAction, TouchEvent,
};
use openmirror_core::transport::adb;
use openmirror_core::transport::encrypted_stream::{connect_and_split, ControlWriter, VideoReader};
use openmirror_core::transport::handoff::HandoffMachine;
use openmirror_core::transport::quic::{connect as quic_connect, QuicConfig, QuicTransport};
use openmirror_core::transport::Transport;
use tokio::io::BufReader;
use tokio::sync::{mpsc, oneshot, Notify};

use crate::cli::{DeviceControlAction, InputCommand, TransportKind};
use crate::error::AppError;
use crate::ipc::{
    self, read_line, write_line, DaemonResult, LocalEndpoint, LocalListener, RpcCommand,
    RpcRequest, RpcResponse, SessionStatus, StateFile, REQUEST_LINE_LIMIT,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_RESULT_TIMEOUT: Duration = Duration::from_secs(45);
const SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(25);
const DISPLAY_NAME: &str = "OpenMirror CLI";

pub fn now_us() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64
}

/// A tap is a down+up pair, a key is a down+up pair, and a scroll is one event.
/// Keeping this pure makes the wire mapping testable without a device.
pub fn build_control_events(command: &InputCommand, timestamp_us: u64) -> Vec<ControlEvent> {
    match command {
        InputCommand::Tap { x, y } => vec![
            ControlEvent::Touch(TouchEvent {
                pointer_id: 0,
                action: TouchAction::Down,
                x: *x,
                y: *y,
                pressure: 1.0,
                timestamp_us,
            }),
            ControlEvent::Touch(TouchEvent {
                pointer_id: 0,
                action: TouchAction::Up,
                x: *x,
                y: *y,
                pressure: 0.0,
                timestamp_us,
            }),
        ],
        InputCommand::Key { keycode } => vec![
            ControlEvent::Key(KeyEvent {
                keycode: *keycode,
                action: KeyAction::Down,
                character: None,
                modifiers: 0,
                timestamp_us,
            }),
            ControlEvent::Key(KeyEvent {
                keycode: *keycode,
                action: KeyAction::Up,
                character: None,
                modifiers: 0,
                timestamp_us,
            }),
        ],
        InputCommand::Scroll { hscroll, vscroll } => vec![ControlEvent::Scroll(ScrollEvent {
            hscroll: *hscroll,
            vscroll: *vscroll,
            timestamp_us,
        })],
        InputCommand::DeviceControl { control } => {
            let action = match control {
                DeviceControlAction::ScreenOff => WireDeviceControlAction::ScreenOff,
                DeviceControlAction::StayAwakeOn => WireDeviceControlAction::StayAwakeOn,
                DeviceControlAction::StayAwakeOff => WireDeviceControlAction::StayAwakeOff,
                DeviceControlAction::Power => WireDeviceControlAction::Power,
                DeviceControlAction::VolumeUp => WireDeviceControlAction::VolumeUp,
                DeviceControlAction::VolumeDown => WireDeviceControlAction::VolumeDown,
            };
            vec![ControlEvent::DeviceControl(DeviceControlEvent {
                action,
                timestamp_us,
            })]
        }
    }
}

/// Compare the SAS words without caring about spacing or case.
pub fn sas_matches(expected: &str, provided: &str) -> bool {
    fn words(value: &str) -> Vec<String> {
        value
            .split_whitespace()
            .map(|word| word.to_ascii_lowercase())
            .collect()
    }
    !expected.trim().is_empty() && words(expected) == words(provided)
}

pub struct SessionMeta {
    pub target: String,
    pub transport: TransportKind,
    pub port: u16,
    pub sas: String,
    pub sas_verified: bool,
    pub route: Option<String>,
    pub key_epoch: Option<u64>,
    pub last_error: Option<String>,
}

impl SessionMeta {
    pub fn status(&self) -> SessionStatus {
        SessionStatus {
            connected: true,
            serial: Some(self.target.clone()),
            transport: Some(self.transport.as_str().to_string()),
            port: Some(self.port),
            sas: Some(self.sas.clone()),
            sas_verified: self.sas_verified,
            route: self.route.clone(),
            key_epoch: self.key_epoch,
            rtt_ms: None,
            abr_bitrate_kbps: None,
            last_error: self.last_error.clone(),
        }
    }

    pub fn note_error(&mut self, code: &str) {
        self.last_error = Some(code.to_string());
    }

    pub fn require_trusted(&self) -> Result<(), AppError> {
        if self.sas_verified {
            Ok(())
        } else {
            Err(AppError::runtime(
                "sas_not_verified",
                "SAS not verified; compare it with the device, then run 'openmirror trust --sas \"<six words>\"'",
            ))
        }
    }

    pub fn require_android_command(&self, command: &str) -> Result<(), AppError> {
        if self.transport == TransportKind::Usb {
            Ok(())
        } else {
            Err(AppError::runtime(
                "unsupported_transport",
                format!(
                    "{command} over Wi-Fi/LAN is not supported in CLI v0; use '--transport usb' (USB or ADB-over-TCP serial)"
                ),
            ))
        }
    }

    pub fn check_sas(&self, provided: &str) -> Result<(), AppError> {
        if sas_matches(&self.sas, provided) {
            Ok(())
        } else {
            Err(AppError::runtime(
                "sas_mismatch",
                "SAS does not match this session; compare it with the device and retry",
            ))
        }
    }
}

/// Route/epoch for the freshly established CLI leg. The CLI has no live
/// handoff loop yet, so this only names the active leg through the same core
/// state machine the desktop uses; it never claims a fallback happened.
fn initial_route(transport: TransportKind) -> (&'static str, u64) {
    let mut machine = HandoffMachine::new(0);
    let transition = match transport {
        TransportKind::Usb => machine.usb_connected(),
        TransportKind::Wifi => machine.lan_established(),
    };
    (
        transition.map(|t| t.to.as_str()).unwrap_or("idle"),
        machine.key_epoch(),
    )
}

enum SessionTransport {
    Usb {
        reader: VideoReader,
        writer: Arc<ControlWriter>,
    },
    Wifi {
        transport: Box<QuicTransport>,
        pairing: PairingSession,
    },
}

impl SessionTransport {
    async fn connect(
        target: &str,
        kind: TransportKind,
        port: u16,
    ) -> Result<(Self, String, bool), AppError> {
        match kind {
            TransportKind::Usb => {
                adb::forward(target, &format!("tcp:{port}"), &format!("tcp:{port}"))
                    .await
                    .map_err(|e| {
                        AppError::runtime("connect_failed", format!("adb forward failed: {e}"))
                    })?;
                let session_id = format!("cli-{}", now_us());
                let (reader, writer, sas) =
                    tokio::time::timeout(CONNECT_TIMEOUT, connect_and_split(port, &session_id))
                        .await
                        .map_err(|_| {
                            AppError::runtime(
                                "timeout",
                                "timed out waiting for the encrypted USB session",
                            )
                        })?
                        .map_err(|e| {
                            AppError::runtime(
                                "connect_failed",
                                format!("encrypted USB session failed: {e}"),
                            )
                        })?;
                Ok((Self::Usb { reader, writer }, sas, false))
            }
            TransportKind::Wifi => {
                let addr = tokio::time::timeout(
                    Duration::from_secs(5),
                    tokio::net::lookup_host((target, port)),
                )
                .await
                .map_err(|_| AppError::runtime("connect_failed", "LAN host lookup timed out"))?
                .map_err(|e| {
                    AppError::runtime("connect_failed", format!("LAN host lookup failed: {e}"))
                })?
                .next()
                .ok_or_else(|| {
                    AppError::runtime("connect_failed", "LAN host resolved to no address")
                })?;

                let identity = load_identity().await?;
                let config = QuicConfig::new(identity.clone(), DISPLAY_NAME);
                let mut transport =
                    tokio::time::timeout(CONNECT_TIMEOUT, quic_connect(addr, config))
                        .await
                        .map_err(|_| AppError::runtime("timeout", "LAN connection timed out"))?
                        .map_err(|e| {
                            AppError::runtime(
                                "connect_failed",
                                format!("LAN connection failed: {e}"),
                            )
                        })?;

                let peer_key = PublicKey::from_slice(&transport.peer_identity()).map_err(|e| {
                    AppError::runtime("connect_failed", format!("invalid peer key: {e}"))
                })?;
                let fingerprint = discovery_fingerprint(&peer_key);
                let pinned = {
                    let fingerprint = fingerprint.clone();
                    tokio::task::spawn_blocking(move || {
                        KeychainPeerPins::new().pinned_key(&fingerprint)
                    })
                    .await
                    .map_err(|e| {
                        AppError::runtime("keychain", format!("pin lookup task failed: {e}"))
                    })?
                    .map_err(|e| AppError::runtime("keychain", format!("pin lookup failed: {e}")))?
                };

                let trusted = match pinned {
                    Some(pin) if pin != peer_key => {
                        Transport::disconnect(&mut transport);
                        return Err(AppError::runtime(
                            "peer_key_mismatch",
                            "LAN peer key does not match the pinned key; refusing to connect",
                        ));
                    }
                    Some(_) => {
                        transport.confirm_sas().await.map_err(|e| {
                            AppError::runtime(
                                "connect_failed",
                                format!("failed to unlock trusted LAN session: {e}"),
                            )
                        })?;
                        true
                    }
                    None => false,
                };

                let endpoint = LanEndpoint {
                    fingerprint_hex: fingerprint,
                    label: DISPLAY_NAME.to_string(),
                    platform: Platform::Android,
                    capabilities: transport.capabilities(),
                    host: target.to_string(),
                    port,
                };
                let pairing = PairingSession::begin(endpoint, identity.public(), peer_key)
                    .map_err(|e| {
                        AppError::runtime("connect_failed", format!("invalid LAN peer: {e}"))
                    })?;
                let sas = pairing.sas().to_string();
                Ok((
                    Self::Wifi {
                        transport: Box::new(transport),
                        pairing,
                    },
                    sas,
                    trusted,
                ))
            }
        }
    }

    async fn next_frame(&mut self) -> Result<(), TransportError> {
        match self {
            // Consume every device frame kind (video, audio, capability reports,
            // identity) so upfront non-video frames never end the session.
            Self::Usb { reader, .. } => reader.read_incoming().await.map(|_| ()),
            Self::Wifi { transport, .. } => transport.recv().await.map(|_| ()),
        }
    }

    async fn send_control(&mut self, events: &[ControlEvent]) -> Result<(), AppError> {
        for event in events {
            match self {
                Self::Usb { writer, .. } => writer.send_control(event).await,
                Self::Wifi { transport, .. } => {
                    Transport::send_control(transport.as_ref(), event).await
                }
            }
            .map_err(|e| AppError::runtime("send_failed", format!("failed to send input: {e}")))?;
        }
        Ok(())
    }

    async fn confirm_sas(&mut self) -> Result<(), AppError> {
        match self {
            Self::Usb { .. } => Ok(()),
            Self::Wifi { transport, pairing } => {
                let pairing = pairing.clone();
                tokio::task::spawn_blocking(move || {
                    pairing.confirm(&KeychainPeerPins::new(), true)
                })
                .await
                .map_err(|e| {
                    AppError::runtime("pairing_failed", format!("pairing task failed: {e}"))
                })?
                .map_err(|e| AppError::runtime("pairing_failed", format!("pairing failed: {e}")))?;
                transport.confirm_sas().await.map_err(|e| {
                    AppError::runtime("trust_failed", format!("failed to unlock LAN session: {e}"))
                })
            }
        }
    }

    fn disconnect(&mut self) {
        if let Self::Wifi { transport, .. } = self {
            Transport::disconnect(transport.as_mut());
        }
    }
}

async fn load_identity() -> Result<KeyPair, AppError> {
    tokio::task::spawn_blocking(|| {
        IdentityStore::new()
            .and_then(|store| store.load_or_generate())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| AppError::runtime("keychain", format!("identity task failed: {e}")))?
    .map_err(|e| AppError::runtime("keychain", format!("OS keychain unavailable: {e}")))
}

struct SessionRequest {
    command: RpcCommand,
    reply: oneshot::Sender<RpcResponse>,
    written: Arc<Notify>,
}

enum Wake {
    Command(Option<SessionRequest>),
    Frame(Result<(), TransportError>),
}

fn transport_error_slug(error: &TransportError) -> &'static str {
    match error {
        TransportError::Connection(_) => "connection_closed",
        TransportError::Protocol(_) => "protocol_error",
        TransportError::Crypto(_) => "crypto_error",
        TransportError::Timeout => "timeout",
        TransportError::Io(_) => "io_error",
    }
}

fn note_transport_result(meta: &mut SessionMeta, result: Result<(), TransportError>) -> bool {
    match result {
        Ok(()) => true,
        Err(error) => {
            meta.note_error(transport_error_slug(&error));
            false
        }
    }
}

async fn run_session_loop(
    meta: &mut SessionMeta,
    transport: &mut SessionTransport,
    mut commands: mpsc::Receiver<SessionRequest>,
) {
    loop {
        // The select result owns no transport borrow, so the match below can
        // use the transport again for the command it just received.
        let wake = tokio::select! {
            command = commands.recv() => Wake::Command(command),
            alive = transport.next_frame() => Wake::Frame(alive),
        };
        match wake {
            Wake::Command(Some(SessionRequest {
                command,
                reply,
                written,
            })) => {
                let (response, stop) = handle_command(meta, transport, command).await;
                if let Some(code) = &response.error_code {
                    meta.note_error(code);
                }
                let _ = reply.send(response);
                if stop {
                    // Let the client's response flush before the socket and
                    // state file are removed on shutdown.
                    written.notified().await;
                    break;
                }
            }
            Wake::Command(None) => break,
            Wake::Frame(result) => {
                if !note_transport_result(meta, result) {
                    eprintln!(
                        "openmirror session ended: {}",
                        meta.last_error.as_deref().unwrap_or("transport_error")
                    );
                    break;
                }
            }
        }
    }
}

async fn handle_command(
    meta: &mut SessionMeta,
    transport: &mut SessionTransport,
    command: RpcCommand,
) -> (RpcResponse, bool) {
    match command {
        RpcCommand::Ping | RpcCommand::Status => {
            (RpcResponse::success_status(meta.status()), false)
        }
        RpcCommand::Trust { sas } => {
            let Some(provided) = sas else {
                return (
                    RpcResponse::error("usage", "trust requires --sas \"<six words>\""),
                    false,
                );
            };
            if let Err(error) = meta.check_sas(&provided) {
                return (RpcResponse::error(error.code, error.message), false);
            }
            if !meta.sas_verified {
                if let Err(error) = transport.confirm_sas().await {
                    return (RpcResponse::error(error.code, error.message), false);
                }
                meta.sas_verified = true;
            }
            (RpcResponse::success_status(meta.status()), false)
        }
        RpcCommand::Input { event } => {
            if let Err(error) = meta.require_trusted() {
                return (RpcResponse::error(error.code, error.message), false);
            }
            if let Err(error) = meta.require_android_command("input") {
                return (RpcResponse::error(error.code, error.message), false);
            }
            let events = build_control_events(&event, now_us());
            if let Err(error) = transport.send_control(&events).await {
                return (RpcResponse::error(error.code, error.message), false);
            }
            (RpcResponse::success_input(event), false)
        }
        RpcCommand::Screenshot => {
            if let Err(error) = meta.require_trusted() {
                return (RpcResponse::error(error.code, error.message), false);
            }
            if let Err(error) = meta.require_android_command("screenshot") {
                return (RpcResponse::error(error.code, error.message), false);
            }
            match tokio::time::timeout(SCREENSHOT_TIMEOUT, adb::screenshot(&meta.target)).await {
                Ok(Ok(bytes)) if !bytes.is_empty() => {
                    (RpcResponse::success_screenshot(&bytes), false)
                }
                Ok(Ok(_)) => (
                    RpcResponse::error("screenshot_failed", "device returned an empty screenshot"),
                    false,
                ),
                Ok(Err(e)) => (
                    RpcResponse::error("screenshot_failed", format!("screenshot failed: {e}")),
                    false,
                ),
                Err(_) => (
                    RpcResponse::error("screenshot_failed", "screenshot timed out"),
                    false,
                ),
            }
        }
        RpcCommand::Disconnect => (
            RpcResponse::success_status(SessionStatus::not_connected()),
            true,
        ),
    }
}

async fn serve_connection(
    stream: ipc::LocalStream,
    token: String,
    commands: mpsc::Sender<SessionRequest>,
) {
    let (read_half, mut write_half) = tokio::io::split(stream);
    let mut reader = BufReader::new(read_half);
    let request = match read_line::<_, RpcRequest>(&mut reader, REQUEST_LINE_LIMIT).await {
        Ok(request) => request,
        Err(error) => {
            let _ = write_line(
                &mut write_half,
                &RpcResponse::error("ipc", format!("invalid request: {error}")),
            )
            .await;
            return;
        }
    };
    if request.token != token {
        let _ = write_line(
            &mut write_half,
            &RpcResponse::error("unauthorized", "invalid session token"),
        )
        .await;
        return;
    }

    let (reply_tx, reply_rx) = oneshot::channel();
    let written = Arc::new(Notify::new());
    if commands
        .send(SessionRequest {
            command: request.command,
            reply: reply_tx,
            written: written.clone(),
        })
        .await
        .is_err()
    {
        let _ = write_line(
            &mut write_half,
            &RpcResponse::error("not_connected", "session is shutting down"),
        )
        .await;
        return;
    }
    let response = match reply_rx.await {
        Ok(response) => response,
        Err(_) => RpcResponse::error("not_connected", "session closed before replying"),
    };
    let _ = write_line(&mut write_half, &response).await;
    written.notify_one();
}

async fn accept_loop(
    listener: LocalListener,
    token: String,
    commands: mpsc::Sender<SessionRequest>,
) {
    loop {
        let Ok(stream) = listener.accept().await else {
            break;
        };
        let token = token.clone();
        let commands = commands.clone();
        tokio::spawn(serve_connection(stream, token, commands));
    }
}

struct CleanupGuard {
    state_path: PathBuf,
    endpoint: LocalEndpoint,
}

impl Drop for CleanupGuard {
    fn drop(&mut self) {
        ipc::remove_state_file(&self.state_path);
        self.endpoint.cleanup();
    }
}

pub async fn run_daemon(
    target: String,
    transport: TransportKind,
    port: u16,
    result_file: PathBuf,
) -> Result<(), AppError> {
    let mut ready = false;
    let result = daemon_inner(&target, transport, port, &result_file, &mut ready).await;
    if let Err(error) = &result {
        if !ready {
            let _ = ipc::write_json_atomic(
                &result_file,
                &DaemonResult {
                    ok: false,
                    status: None,
                    error_code: Some(error.code.clone()),
                    error: Some(error.message.clone()),
                },
            );
        }
    }
    result
}

async fn daemon_inner(
    target: &str,
    transport_kind: TransportKind,
    port: u16,
    result_file: &std::path::Path,
    ready: &mut bool,
) -> Result<(), AppError> {
    let (transport, sas, trusted) = SessionTransport::connect(target, transport_kind, port).await?;
    let (route, key_epoch) = initial_route(transport_kind);
    let meta = SessionMeta {
        target: target.to_string(),
        transport: transport_kind,
        port,
        sas,
        sas_verified: trusted,
        route: Some(route.to_string()),
        key_epoch: Some(key_epoch),
        last_error: None,
    };

    let state_dir = ipc::state_dir();
    let listener = LocalListener::bind(&state_dir)
        .await
        .map_err(|e| AppError::runtime("session", format!("failed to bind local socket: {e}")))?;
    let token = ipc::random_token();
    let state_path = ipc::state_file_path(&state_dir);
    let state = StateFile {
        pid: std::process::id(),
        token: token.clone(),
        endpoint: listener.endpoint.clone(),
    };
    ipc::write_state_file(&state_path, &state)
        .map_err(|e| AppError::runtime("session", format!("failed to write session state: {e}")))?;
    let _cleanup = CleanupGuard {
        state_path,
        endpoint: listener.endpoint.clone(),
    };

    ipc::write_json_atomic(
        result_file,
        &DaemonResult {
            ok: true,
            status: Some(meta.status()),
            error_code: None,
            error: None,
        },
    )
    .map_err(|e| {
        AppError::runtime(
            "session",
            format!("failed to report session readiness: {e}"),
        )
    })?;
    *ready = true;

    let (command_tx, command_rx) = mpsc::channel(16);
    let accept = tokio::spawn(accept_loop(listener, token, command_tx));
    let mut meta = meta;
    let mut transport = transport;
    run_session_loop(&mut meta, &mut transport, command_rx).await;
    accept.abort();
    transport.disconnect();
    Ok(())
}

pub async fn connect(
    target: String,
    transport: TransportKind,
    port: u16,
) -> Result<SessionStatus, AppError> {
    let state_dir = ipc::state_dir();
    let state_path = ipc::state_file_path(&state_dir);
    if ipc::read_state_file(&state_path).is_some() {
        match ipc::request(&state_dir, RpcCommand::Ping).await {
            Ok(_) => {
                return Err(AppError::runtime(
                    "already_connected",
                    "a session is already active; run 'openmirror disconnect' first",
                ))
            }
            Err(error) if error.code == "not_connected" => {
                ipc::remove_state_file(&state_path);
            }
            Err(error) => return Err(error),
        }
    }

    let result_file = state_dir.join(format!(
        "connect-{}-{}.json",
        std::process::id(),
        ipc::random_token()
    ));
    let executable = std::env::current_exe()
        .map_err(|e| AppError::runtime("connect_failed", format!("cannot find CLI binary: {e}")))?;
    let mut command = tokio::process::Command::new(executable);
    command
        .arg("__session-daemon")
        .arg(&target)
        .arg("--transport")
        .arg(transport.as_str())
        .arg("--port")
        .arg(port.to_string())
        .arg("--result-file")
        .arg(&result_file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    let mut child = command.spawn().map_err(|e| {
        AppError::runtime("connect_failed", format!("failed to start session: {e}"))
    })?;

    let deadline = tokio::time::Instant::now() + CONNECT_RESULT_TIMEOUT;
    loop {
        if let Some(result) = read_result(&result_file) {
            ipc::remove_state_file(&result_file);
            return match result {
                Ok(result) if result.ok => result.status.ok_or_else(|| {
                    AppError::runtime("connect_failed", "session reported no status")
                }),
                Ok(result) => Err(AppError::runtime(
                    result.error_code.unwrap_or_else(|| "connect_failed".into()),
                    result
                        .error
                        .unwrap_or_else(|| "session failed to connect".into()),
                )),
                Err(_) => {
                    // A partially written file should not happen (atomic rename),
                    // but retry until the deadline instead of failing early.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
        }

        if let Ok(Some(status)) = child.try_wait() {
            if let Some(Ok(result)) = read_result(&result_file) {
                ipc::remove_state_file(&result_file);
                if result.ok {
                    return result.status.ok_or_else(|| {
                        AppError::runtime("connect_failed", "session reported no status")
                    });
                }
                return Err(AppError::runtime(
                    result.error_code.unwrap_or_else(|| "connect_failed".into()),
                    result
                        .error
                        .unwrap_or_else(|| "session failed to connect".into()),
                ));
            }
            return Err(AppError::runtime(
                "connect_failed",
                format!("session process exited before connecting ({status})"),
            ));
        }

        if tokio::time::Instant::now() >= deadline {
            let _ = child.kill().await;
            ipc::remove_state_file(&result_file);
            return Err(AppError::runtime(
                "timeout",
                "timed out waiting for the session to connect",
            ));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn read_result(path: &std::path::Path) -> Option<Result<DaemonResult, ()>> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(serde_json::from_str(&text).map_err(|_| ()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_events_map_to_core_control_events() {
        let tap = build_control_events(&InputCommand::Tap { x: 10.0, y: 20.0 }, 7);
        assert_eq!(tap.len(), 2);
        assert!(matches!(
            &tap[0],
            ControlEvent::Touch(TouchEvent {
                action: TouchAction::Down,
                pointer_id: 0,
                x,
                y,
                timestamp_us: 7,
                ..
            }) if *x == 10.0 && *y == 20.0
        ));
        assert!(matches!(
            &tap[1],
            ControlEvent::Touch(TouchEvent {
                action: TouchAction::Up,
                ..
            })
        ));

        let key = build_control_events(&InputCommand::Key { keycode: 4 }, 9);
        assert_eq!(key.len(), 2);
        assert!(matches!(
            &key[0],
            ControlEvent::Key(KeyEvent {
                keycode: 4,
                action: KeyAction::Down,
                timestamp_us: 9,
                ..
            })
        ));
        assert!(matches!(
            &key[1],
            ControlEvent::Key(KeyEvent {
                keycode: 4,
                action: KeyAction::Up,
                ..
            })
        ));

        let scroll = build_control_events(
            &InputCommand::Scroll {
                hscroll: -1.0,
                vscroll: 2.0,
            },
            11,
        );
        assert_eq!(
            scroll,
            vec![ControlEvent::Scroll(ScrollEvent {
                hscroll: -1.0,
                vscroll: 2.0,
                timestamp_us: 11,
            })]
        );

        let device = build_control_events(
            &InputCommand::DeviceControl {
                control: DeviceControlAction::ScreenOff,
            },
            13,
        );
        assert_eq!(
            device,
            vec![ControlEvent::DeviceControl(DeviceControlEvent {
                action: WireDeviceControlAction::ScreenOff,
                timestamp_us: 13,
            })]
        );
    }

    #[test]
    fn sas_comparison_is_whitespace_and_case_insensitive() {
        assert!(sas_matches("one two three", " One   Two\tThree "));
        assert!(!sas_matches("one two three", "one two four"));
        assert!(!sas_matches("", ""));
    }

    #[test]
    fn sas_gate_blocks_input_until_trusted() {
        let mut meta = SessionMeta {
            target: "SER".into(),
            transport: TransportKind::Usb,
            port: 7100,
            sas: "one two three".into(),
            sas_verified: false,
            route: Some("usb_active".into()),
            key_epoch: Some(1),
            last_error: None,
        };
        let error = meta
            .require_trusted()
            .expect_err("unverified input must fail");
        assert_eq!(error.code, "sas_not_verified");
        assert_eq!(
            meta.check_sas("one two four").unwrap_err().code,
            "sas_mismatch"
        );
        meta.check_sas("one two three").unwrap();
        meta.sas_verified = true;
        meta.require_trusted().unwrap();
        assert_eq!(
            meta.status(),
            SessionStatus {
                connected: true,
                serial: Some("SER".into()),
                transport: Some("usb".into()),
                port: Some(7100),
                sas: Some("one two three".into()),
                sas_verified: true,
                route: Some("usb_active".into()),
                key_epoch: Some(1),
                rtt_ms: None,
                abr_bitrate_kbps: None,
                last_error: None,
            }
        );
        meta.require_android_command("input").unwrap();

        let wifi = SessionMeta {
            target: "phone.local".into(),
            transport: TransportKind::Wifi,
            port: 7200,
            sas: "one two three".into(),
            sas_verified: true,
            route: Some("lan_fallback".into()),
            key_epoch: Some(1),
            last_error: None,
        };
        let error = wifi
            .require_android_command("input")
            .expect_err("LAN input is not wired end-to-end yet");
        assert_eq!(error.code, "unsupported_transport");
        assert!(error.message.contains("--transport usb"));
    }

    #[test]
    fn lan_sas_comes_from_core_pairing_session() {
        use openmirror_core::discovery::pairing::PairingStatus;
        use openmirror_core::error::DiscoveryError;
        use std::cell::RefCell;
        use std::collections::HashMap;

        #[derive(Default)]
        struct MemPins(RefCell<HashMap<String, PublicKey>>);
        impl PeerPinStore for MemPins {
            fn pinned_key(&self, fp: &str) -> Result<Option<PublicKey>, DiscoveryError> {
                Ok(self.0.borrow().get(fp).copied())
            }
            fn pin_key(&self, fp: &str, key: &PublicKey) -> Result<(), DiscoveryError> {
                self.0.borrow_mut().insert(fp.to_string(), *key);
                Ok(())
            }
            fn unpin(&self, fp: &str) -> Result<(), DiscoveryError> {
                self.0.borrow_mut().remove(fp);
                Ok(())
            }
        }

        let local = KeyPair::generate();
        let peer = KeyPair::generate();
        let endpoint = LanEndpoint {
            fingerprint_hex: discovery_fingerprint(&peer.public()),
            label: DISPLAY_NAME.into(),
            platform: Platform::Android,
            capabilities: 0,
            host: "127.0.0.1".into(),
            port: 7200,
        };
        let pairing = PairingSession::begin(endpoint, local.public(), peer.public()).unwrap();
        let meta = SessionMeta {
            target: "127.0.0.1".into(),
            transport: TransportKind::Wifi,
            port: 7200,
            sas: pairing.sas().to_string(),
            sas_verified: false,
            route: Some("lan_fallback".into()),
            key_epoch: Some(1),
            last_error: None,
        };
        meta.check_sas(pairing.sas()).unwrap();
        let pins = MemPins::default();
        assert_eq!(
            pairing.confirm(&pins, true).unwrap(),
            PairingStatus::Trusted
        );
        assert_eq!(
            pairing.confirm(&pins, true).unwrap(),
            PairingStatus::AlreadyTrusted
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ipc_rejects_wrong_session_token() {
        let (client, server) = tokio::net::UnixStream::pair().unwrap();
        let (commands, _command_rx) = mpsc::channel(1);
        let task = tokio::spawn(serve_connection(server, "expected".into(), commands));

        let (read_half, mut write_half) = tokio::io::split(client);
        let mut reader = BufReader::new(read_half);
        write_line(
            &mut write_half,
            &RpcRequest {
                token: "wrong".into(),
                command: RpcCommand::Status,
            },
        )
        .await
        .unwrap();
        let response: RpcResponse = read_line(&mut reader, 4096).await.unwrap();
        assert!(!response.ok);
        assert_eq!(response.error_code.as_deref(), Some("unauthorized"));
        task.await.unwrap();
    }

    #[test]
    fn connected_status_carries_route_epoch_and_error_but_not_fake_metrics() {
        let (route, epoch) = initial_route(TransportKind::Usb);
        let mut meta = SessionMeta {
            target: "SER".into(),
            transport: TransportKind::Usb,
            port: 7100,
            sas: "one two three".into(),
            sas_verified: false,
            route: Some(route.into()),
            key_epoch: Some(epoch),
            last_error: None,
        };
        meta.note_error("send_failed");
        let status = meta.status();
        assert_eq!(status.route.as_deref(), Some("usb_active"));
        assert_eq!(status.key_epoch, Some(1));
        assert_eq!(status.last_error.as_deref(), Some("send_failed"));
        assert_eq!(status.rtt_ms, None);
        assert_eq!(status.abr_bitrate_kbps, None);
        let (wifi_route, wifi_epoch) = initial_route(TransportKind::Wifi);
        assert_eq!(wifi_route, "lan_fallback");
        assert_eq!(wifi_epoch, 1);
    }

    #[test]
    fn transport_result_keeps_session_alive_and_records_error_slug() {
        let mut meta = SessionMeta {
            target: "SER".into(),
            transport: TransportKind::Usb,
            port: 7100,
            sas: "one two three".into(),
            sas_verified: false,
            route: Some("usb_active".into()),
            key_epoch: Some(1),
            last_error: None,
        };
        assert!(note_transport_result(&mut meta, Ok(())));
        assert_eq!(meta.last_error, None);
        assert!(!note_transport_result(
            &mut meta,
            Err(TransportError::Protocol(
                openmirror_core::error::ProtocolError::InvalidFrame("bad frame".into())
            ))
        ));
        assert_eq!(meta.last_error.as_deref(), Some("protocol_error"));
    }

    #[test]
    fn daemon_result_round_trips_as_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("result.json");
        ipc::write_json_atomic(
            &path,
            &DaemonResult {
                ok: false,
                status: None,
                error_code: Some("connect_failed".into()),
                error: Some("nope".into()),
            },
        )
        .unwrap();
        let parsed: DaemonResult =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(!parsed.ok);
        assert_eq!(parsed.error_code.as_deref(), Some("connect_failed"));
    }
}
