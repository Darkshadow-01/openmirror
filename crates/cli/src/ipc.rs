// Local session IPC between the CLI client and its detached session process.
// Device traffic remains on the encrypted core transports; this channel only
// carries CLI commands/results and is protected by a random per-session token
// (plus a 0600 Unix socket / state file).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rand::rngs::OsRng;
use rand::RngCore;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

use crate::cli::InputCommand;
use crate::error::AppError;

pub const REQUEST_LINE_LIMIT: usize = 1 << 20;
pub const RESPONSE_LINE_LIMIT: usize = 64 << 20;
const IPC_TIMEOUT: Duration = Duration::from_secs(5);
const SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LocalEndpoint {
    #[cfg(unix)]
    pub path: PathBuf,
    #[cfg(not(unix))]
    pub address: String,
}

impl LocalEndpoint {
    pub fn cleanup(&self) {
        #[cfg(unix)]
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StateFile {
    pub pid: u32,
    pub token: String,
    pub endpoint: LocalEndpoint,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionStatus {
    pub connected: bool,
    pub serial: Option<String>,
    pub transport: Option<String>,
    pub port: Option<u16>,
    pub sas: Option<String>,
    pub sas_verified: bool,
    /// Handoff route/state (`usb_active`, `lan_fallback`, …) when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    /// Fresh-leg key epoch for the active transport, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_epoch: Option<u64>,
    /// Measured LAN heartbeat RTT, when the session measures heartbeats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtt_ms: Option<u32>,
    /// Latest ABR target bitrate, when the session runs audio/ABR feedback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abr_bitrate_kbps: Option<u32>,
    /// Most recent stable error code observed in the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

impl SessionStatus {
    pub fn not_connected() -> Self {
        Self {
            connected: false,
            serial: None,
            transport: None,
            port: None,
            sas: None,
            sas_verified: false,
            route: None,
            key_epoch: None,
            rtt_ms: None,
            abr_bitrate_kbps: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcRequest {
    pub token: String,
    #[serde(flatten)]
    pub command: RpcCommand,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum RpcCommand {
    Ping,
    Status,
    Trust { sas: Option<String> },
    Input { event: InputCommand },
    Screenshot,
    Disconnect,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RpcResponse {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<SessionStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<InputCommand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl RpcResponse {
    pub fn success_status(status: SessionStatus) -> Self {
        Self {
            ok: true,
            status: Some(status),
            ..Self::default()
        }
    }

    pub fn success_input(input: InputCommand) -> Self {
        Self {
            ok: true,
            input: Some(input),
            ..Self::default()
        }
    }

    pub fn success_screenshot(bytes: &[u8]) -> Self {
        use base64::Engine;
        Self {
            ok: true,
            screenshot_b64: Some(base64::engine::general_purpose::STANDARD.encode(bytes)),
            screenshot_bytes: Some(bytes.len()),
            ..Self::default()
        }
    }

    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error_code: Some(code.into()),
            error: Some(message.into()),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonResult {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<SessionStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn state_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("OPENMIRROR_CLI_STATE_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("openmirror")
}

pub fn state_file_path(state_dir: &Path) -> PathBuf {
    state_dir.join("session.json")
}

pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

fn set_private_permissions(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

pub fn write_state_file(path: &Path, state: &StateFile) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    write_json_atomic(path, state)
}

pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let data = serde_json::to_vec(value).map_err(|e| io::Error::other(e.to_string()))?;
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, data)?;
    let _ = set_private_permissions(&tmp);
    fs::rename(&tmp, path)?;
    Ok(())
}

pub fn read_state_file(path: &Path) -> Option<StateFile> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn remove_state_file(path: &Path) {
    let _ = fs::remove_file(path);
}

#[cfg(unix)]
pub type LocalStream = tokio::net::UnixStream;

#[cfg(not(unix))]
pub type LocalStream = tokio::net::TcpStream;

pub struct LocalListener {
    #[cfg(unix)]
    inner: tokio::net::UnixListener,
    #[cfg(not(unix))]
    inner: tokio::net::TcpListener,
    pub endpoint: LocalEndpoint,
}

impl LocalListener {
    pub async fn bind(state_dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(state_dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = state_dir.join("session.sock");
            let _ = fs::remove_file(&path);
            let inner = tokio::net::UnixListener::bind(&path)?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
            Ok(Self {
                inner,
                endpoint: LocalEndpoint { path },
            })
        }
        #[cfg(not(unix))]
        {
            let inner = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
            let address = inner.local_addr()?.to_string();
            Ok(Self {
                inner,
                endpoint: LocalEndpoint { address },
            })
        }
    }

    pub async fn accept(&self) -> io::Result<LocalStream> {
        #[cfg(unix)]
        {
            let (stream, _) = self.inner.accept().await?;
            Ok(stream)
        }
        #[cfg(not(unix))]
        {
            let (stream, _) = self.inner.accept().await?;
            Ok(stream)
        }
    }
}

pub async fn connect_endpoint(endpoint: &LocalEndpoint) -> io::Result<LocalStream> {
    #[cfg(unix)]
    {
        tokio::net::UnixStream::connect(&endpoint.path).await
    }
    #[cfg(not(unix))]
    {
        tokio::net::TcpStream::connect(&endpoint.address).await
    }
}

pub async fn write_line<W: AsyncWrite + Unpin, T: Serialize>(
    writer: &mut W,
    value: &T,
) -> io::Result<()> {
    let mut data = serde_json::to_vec(value).map_err(|e| io::Error::other(e.to_string()))?;
    data.push(b'\n');
    writer.write_all(&data).await?;
    writer.flush().await
}

pub async fn read_line<R: AsyncRead + Unpin, T: DeserializeOwned>(
    reader: &mut BufReader<R>,
    limit: usize,
) -> Result<T, String> {
    let mut line = String::new();
    let n = reader
        .read_line(&mut line)
        .await
        .map_err(|e| format!("ipc read failed: {e}"))?;
    if n == 0 {
        return Err("ipc connection closed".into());
    }
    if line.len() > limit {
        return Err("ipc message too large".into());
    }
    serde_json::from_str(&line).map_err(|e| format!("invalid ipc message: {e}"))
}

/// Send one RPC request to the active daemon. Fails with `not_connected` when
/// no state file exists or the daemon is unreachable/stale.
pub async fn request(state_dir: &Path, command: RpcCommand) -> Result<RpcResponse, AppError> {
    let state_path = state_file_path(state_dir);
    let state = read_state_file(&state_path).ok_or_else(|| {
        AppError::runtime(
            "not_connected",
            "no active session (run 'openmirror connect <device>')",
        )
    })?;
    let timeout = match &command {
        RpcCommand::Screenshot => SCREENSHOT_TIMEOUT,
        _ => IPC_TIMEOUT,
    };
    let response = tokio::time::timeout(timeout, async {
        let stream = connect_endpoint(&state.endpoint).await.map_err(|_| {
            AppError::runtime(
                "not_connected",
                "session is not reachable (stale session state)",
            )
        })?;
        let (read_half, mut write_half) = tokio::io::split(stream);
        let mut reader = BufReader::new(read_half);
        let request = RpcRequest {
            token: state.token,
            command,
        };
        write_line(&mut write_half, &request)
            .await
            .map_err(|e| AppError::runtime("ipc", format!("failed to send request: {e}")))?;
        read_line::<_, RpcResponse>(&mut reader, RESPONSE_LINE_LIMIT)
            .await
            .map_err(|e| AppError::runtime("ipc", e))
    })
    .await
    .map_err(|_| AppError::runtime("timeout", "session request timed out"))??;

    if response.ok {
        Ok(response)
    } else {
        Err(AppError::runtime(
            response
                .error_code
                .unwrap_or_else(|| "session_error".into()),
            response
                .error
                .unwrap_or_else(|| "session command failed".into()),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn line_round_trip_over_duplex() {
        let (mut client, server) = tokio::io::duplex(4096);
        let (server_read, mut server_write) = tokio::io::split(server);
        let mut server_reader = BufReader::new(server_read);

        let send = tokio::spawn(async move {
            let request = RpcRequest {
                token: "t".into(),
                command: RpcCommand::Status,
            };
            write_line(&mut client, &request).await.unwrap();
            let mut client = BufReader::new(client);
            let response: RpcResponse = read_line(&mut client, 4096).await.unwrap();
            assert!(response.ok);
        });

        let received: RpcRequest = read_line(&mut server_reader, 4096).await.unwrap();
        assert!(matches!(received.command, RpcCommand::Status));
        write_line(
            &mut server_write,
            &RpcResponse::success_status(SessionStatus::not_connected()),
        )
        .await
        .unwrap();
        send.await.unwrap();
    }

    #[test]
    fn state_file_round_trip_uses_private_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let path = state_file_path(dir.path());
        let endpoint = LocalEndpoint {
            #[cfg(unix)]
            path: dir.path().join("session.sock"),
            #[cfg(not(unix))]
            address: "127.0.0.1:1234".into(),
        };
        let state = StateFile {
            pid: 1,
            token: "abc".into(),
            endpoint,
        };
        write_state_file(&path, &state).unwrap();
        let loaded = read_state_file(&path).unwrap();
        assert_eq!(loaded.token, "abc");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        remove_state_file(&path);
        assert!(read_state_file(&path).is_none());
    }
}
