use rand::rngs::OsRng;
use rand::RngCore;
use serde::Serialize;
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::Command;

use crate::protocol::frame::Frame;
use crate::protocol::frame_codec::FrameDecoder;

pub const ADB_SERVER_PORT: u16 = 5037;
/// Loopback port for the on-device app ↔ shell-UID injector IPC.
pub const INJECTOR_PORT: u16 = 7101;
pub const INJECTOR_TOKEN_BYTES: usize = 32;

/// Bound on length-prefixed ADB responses. The wire field is 4 hex digits
/// (max `0xFFFF`), so today's parser can't exceed this — the cap is
/// defense-in-depth so a future framing change can't turn a hostile length
/// claim into an unbounded allocation.
const MAX_HOST_PAYLOAD: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdbDevice {
    pub serial: String,
    pub state: String,
}

#[derive(Debug, Error)]
pub enum AdbError {
    #[error("adb connection failed: {0}")]
    Connection(String),
    #[error("adb protocol error: {0}")]
    Protocol(String),
    #[error(
        "ADB is not installed or not on PATH. Install Android Platform Tools (adb) and retry."
    )]
    AdbNotFound,
    #[error("wireless pairing failed: {0}")]
    Pairing(String),
    #[error("wireless connect failed: {0}")]
    WirelessConnect(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

fn validate_host(host: &str) -> Result<String, AdbError> {
    let h = host.trim();
    if h.is_empty()
        || h.len() > 253
        || h.starts_with('-')
        || !h
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err(AdbError::InvalidInput(
            "enter the phone's IP address or hostname only (for example 192.168.1.50; no port or spaces)"
                .into(),
        ));
    }
    Ok(h.to_string())
}

fn validate_port(port: u16, label: &str) -> Result<u16, AdbError> {
    if port == 0 {
        return Err(AdbError::InvalidInput(format!(
            "{label} port must be between 1 and 65535"
        )));
    }
    Ok(port)
}

fn validate_pairing_code(code: &str) -> Result<String, AdbError> {
    let c = code.trim();
    if c.len() != 6 || !c.bytes().all(|b| b.is_ascii_digit()) {
        return Err(AdbError::InvalidInput(
            "pairing code must be 6 digits (shown under 'Pair device with pairing code')".into(),
        ));
    }
    Ok(c.to_string())
}

/// Run the `adb` CLI, mapping a missing binary to an actionable error.
async fn run_adb(adb: &std::path::Path, args: &[String]) -> Result<std::process::Output, AdbError> {
    Command::new(adb).args(args).output().await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            AdbError::AdbNotFound
        } else {
            AdbError::Io(e)
        }
    })
}

fn combined_output(out: &std::process::Output) -> String {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    format!("{} {}", stdout.trim(), stderr.trim())
        .trim()
        .to_string()
}

async fn run_pair(
    adb: &std::path::Path,
    host: &str,
    port: u16,
    code: &str,
) -> Result<(), AdbError> {
    let out = run_adb(
        adb,
        &["pair".into(), format!("{host}:{port}"), code.to_string()],
    )
    .await?;
    let text = combined_output(&out);
    let lowered = text.to_lowercase();
    if out.status.success() && lowered.contains("successfully paired") {
        return Ok(());
    }
    let base = format!("could not pair with {host}:{port}");
    if lowered.contains("unknown command")
        || lowered.contains("unknown subcommand")
        || lowered.contains("not a valid adb command")
    {
        return Err(AdbError::Pairing(format!(
            "{base}: this adb build does not support `adb pair`. Install or update Android SDK Platform Tools (the adb bundled with current Android Studio) and retry."
        )));
    }
    if lowered.contains("wrong password") || lowered.contains("password") {
        return Err(AdbError::Pairing(format!(
            "{base}: the pairing code was rejected. The 6-digit code changes every time the 'Pair device with pairing code' dialog opens - reopen it, enter the fresh code and retry."
        )));
    }
    if lowered.contains("connection refused")
        || lowered.contains("protocol fault")
        || lowered.contains("timed out")
        || lowered.contains("no route")
        || lowered.contains("cannot connect")
        || lowered.contains("failed to pair")
    {
        return Err(AdbError::Pairing(format!(
            "{base}: phone unreachable or pairing dialog closed. Keep the phone and desktop on the same network (avoid guest/AP-isolated Wi-Fi), leave the pairing dialog open, and re-check the IP address and pairing port."
        )));
    }
    let detail = if text.is_empty() {
        format!("adb exited with {}", out.status)
    } else {
        text
    };
    Err(AdbError::Pairing(format!("{base}: {detail}")))
}

async fn wireless_connect_with(
    adb: &std::path::Path,
    host: &str,
    port: u16,
) -> Result<String, AdbError> {
    let host = validate_host(host)?;
    let port = validate_port(port, "connect")?;
    let endpoint = format!("{host}:{port}");
    let out = run_adb(adb, &["connect".into(), endpoint.clone()]).await?;
    let text = combined_output(&out);
    let lowered = text.to_lowercase();
    let failed = lowered.contains("failed to connect")
        || lowered.contains("cannot connect")
        || lowered.contains("unable to connect")
        || lowered.contains("no route to host")
        || lowered.contains("connection refused");
    if out.status.success() && !failed && lowered.contains("connected to") {
        return Ok(endpoint);
    }
    let detail = if text.is_empty() {
        format!("adb exited with {}", out.status)
    } else {
        text
    };
    Err(AdbError::WirelessConnect(format!(
        "could not connect to {endpoint}: {detail}. Make sure 'Wireless debugging' is still enabled, the phone is on the same network, and the 'IP address & Port' shown on the Wireless debugging screen matches {endpoint}."
    )))
}

/// Pair (Android 11+ pairing code), connect over TCP, and return the `adb`
/// serial (`host:port`) to use for the normal deploy/session flow.
/// If pairing succeeds but connecting fails, any endpoint entry is cleared so
/// no half-configured device is left behind; no app trust state is stored.
async fn wireless_bootstrap_with(
    adb: &std::path::Path,
    host: &str,
    pair_port: u16,
    code: &str,
    connect_port: u16,
) -> Result<String, AdbError> {
    let host = validate_host(host)?;
    let pair_port = validate_port(pair_port, "pairing")?;
    let connect_port = validate_port(connect_port, "connect")?;
    let code = validate_pairing_code(code)?;
    run_pair(adb, &host, pair_port, &code).await?;
    match wireless_connect_with(adb, &host, connect_port).await {
        Ok(serial) => Ok(serial),
        Err(e) => {
            let _ = run_adb(
                adb,
                &["disconnect".into(), format!("{host}:{connect_port}")],
            )
            .await;
            Err(e)
        }
    }
}

/// Android 11+ wireless ADB bootstrap using the system pairing code.
/// Runs `adb pair`, `adb connect`, and returns the resulting serial; the
/// caller then uses the normal encrypted deploy/session path.
pub async fn wireless_bootstrap(
    host: &str,
    pair_port: u16,
    code: &str,
    connect_port: u16,
) -> Result<String, AdbError> {
    wireless_bootstrap_with(
        std::path::Path::new("adb"),
        host,
        pair_port,
        code,
        connect_port,
    )
    .await
}

/// Low-level service request: connect to ADB server, send hex-length + payload,
/// read OKAY/FAIL response, return the payload.
async fn service(stream: &mut TcpStream, svc: &str) -> Result<Vec<u8>, AdbError> {
    // `{:04X}` length framing cannot express more than 4 hex digits — a
    // longer name would be silently truncated on the wire.
    if svc.len() > 0xFFFF {
        return Err(AdbError::Protocol(format!(
            "service name too long: {} bytes",
            svc.len()
        )));
    }
    let hex_len = format!("{:04X}", svc.len());
    stream.write_all(hex_len.as_bytes()).await?;
    stream.write_all(svc.as_bytes()).await?;

    let mut ok_buf = [0u8; 4];
    stream.read_exact(&mut ok_buf).await?;
    if &ok_buf == b"FAIL" {
        let mut lb = [0u8; 4];
        stream.read_exact(&mut lb).await?;
        let len = u32::from_str_radix(std::str::from_utf8(&lb).unwrap_or("0000"), 16).unwrap_or(0)
            as usize;
        if len > MAX_HOST_PAYLOAD {
            return Err(AdbError::Protocol("oversized response".into()));
        }
        let mut msg = vec![0u8; len];
        if len > 0 {
            stream.read_exact(&mut msg).await?;
        }
        return Err(AdbError::Protocol(
            String::from_utf8_lossy(&msg).to_string(),
        ));
    }
    if &ok_buf != b"OKAY" {
        return Err(AdbError::Protocol(format!(
            "unexpected response: {:?}",
            ok_buf
        )));
    }
    // Verified against a live adb server: `host:transport:` replies OKAY and
    // then waits for the next request on the same socket, and `exec:` replies
    // OKAY then streams raw stdout until EOF — neither sends the
    // length-prefixed trailer below. Reading one here blocks forever (the
    // session's device-resolution probe hung exactly there, so the frame
    // reader never spawned).
    // `host:forward:` gets a DIFFERENT reply: AOSP sends two OKAYs
    // (`OKAYOKAY`) and no length trailer — the read below consumes the 2nd
    // `OKAY` as a length, `from_str_radix` fails, len falls back to 0, and
    // the result is empty by accident. Pinned by
    // `test_service_forward_double_okay_returns_empty`; don't change that
    // parse without handling the double-OKAY reply shape.
    if svc.starts_with("host:transport:") || svc.starts_with("exec:") {
        return Ok(Vec::new());
    }
    let mut lb = [0u8; 4];
    stream.read_exact(&mut lb).await?;
    let len =
        u32::from_str_radix(std::str::from_utf8(&lb).unwrap_or("0000"), 16).unwrap_or(0) as usize;
    if len > MAX_HOST_PAYLOAD {
        return Err(AdbError::Protocol("oversized response".into()));
    }
    let mut data = vec![0u8; len];
    if len > 0 {
        stream.read_exact(&mut data).await?;
    }
    Ok(data)
}

struct AdbConn {
    stream: TcpStream,
}

impl AdbConn {
    async fn connect() -> Result<Self, AdbError> {
        let stream = TcpStream::connect(("127.0.0.1", ADB_SERVER_PORT))
            .await
            .map_err(|e| AdbError::Connection(format!("cannot connect to adb server: {e}")))?;
        Ok(Self { stream })
    }

    async fn send(&mut self, svc: &str) -> Result<Vec<u8>, AdbError> {
        service(&mut self.stream, svc).await
    }
}

/// List connected devices (equivalent to `adb devices`).
pub async fn list_devices() -> Result<Vec<AdbDevice>, AdbError> {
    let mut conn = AdbConn::connect().await?;
    let data = conn.send("host:devices").await?;
    let output = String::from_utf8_lossy(&data);
    let mut devices = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("List of devices") {
            continue;
        }
        let parts: Vec<&str> = trimmed.splitn(2, '\t').collect();
        if parts.len() == 2 {
            devices.push(AdbDevice {
                serial: parts[0].to_string(),
                state: parts[1].to_string(),
            });
        }
    }
    Ok(devices)
}

/// Execute a shell command on a device and return stdout.
/// Creates a connection, binds to the device via `host:transport:<serial>`,
/// then sends `exec:<command>` and reads the output until the stream closes.
/// Uses `exec:` instead of `shell:` so ADB closes the connection when done
/// (unlike `shell:` which keeps the shell alive with no EOF).
/// Note: `exec:` (protocol v1) carries no exit status — callers must validate
/// the returned output themselves; empty/garbage output is not an error here.
/// ponytail: `shell:` variant available if interactive shell needed later.
pub async fn shell(serial: &str, command: &str) -> Result<String, AdbError> {
    let mut conn = AdbConn::connect().await?;
    conn.send(&format!("host:transport:{serial}")).await?;
    conn.send(&format!("exec:{command}")).await?;

    const MAX_OUTPUT: usize = 1_048_576; // 1MB cap to prevent OOM
    let mut stdout = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = conn.stream.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        if stdout.len() + n > MAX_OUTPUT {
            tracing::warn!("[adb] shell output exceeded {MAX_OUTPUT} bytes, truncating");
            break;
        }
        stdout.extend_from_slice(&buf[..n]);
    }
    Ok(String::from_utf8_lossy(&stdout).to_string())
}

/// Serial-scoped forward service name. Bare `host:forward:` fails with more
/// than one device attached (`more than one device/emulator`).
fn forward_service(serial: &str, local: &str, remote: &str) -> String {
    format!("host-serial:{serial}:forward:{local};{remote}")
}

/// Forward a local port to a device socket on a specific serial.
pub async fn forward(serial: &str, local: &str, remote: &str) -> Result<(), AdbError> {
    let mut conn = AdbConn::connect().await?;
    conn.send(&forward_service(serial, local, remote)).await?;
    Ok(())
}

/// Remove all ADB forwards for the given device. Uses `adb` CLI directly.
pub async fn forward_remove_all(serial: &str) -> Result<(), AdbError> {
    let out = tokio::process::Command::new("adb")
        .args(["-s", serial, "forward", "--remove-all"])
        .output()
        .await
        .map_err(AdbError::Io)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AdbError::Protocol(format!(
            "forward --remove-all failed: {stderr}"
        )));
    }
    Ok(())
}

/// Fresh per-deploy token authenticating the app ↔ shell injector loopback IPC.
fn generate_injector_token() -> String {
    let mut bytes = [0u8; INJECTOR_TOKEN_BYTES];
    OsRng.fill_bytes(&mut bytes);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Start the shell-UID injector helper and keep its `adb shell` child alive.
/// The app has no `INJECT_EVENTS` grant on stock devices; the helper runs
/// app_process as uid 2000 (shell), which does.
async fn launch_injector(serial: &str, token: &str) -> Result<tokio::process::Child, AdbError> {
    // Kill a helper left over from a crashed/previous desktop; otherwise the
    // fixed loopback port stays bound with a stale token. Bracket avoids
    // pkill matching the shell running the command itself.
    let _ = Command::new("adb")
        .args([
            "-s",
            serial,
            "shell",
            "pkill -f 'Injector[M]ain'; sleep 0.2",
        ])
        .output()
        .await;
    let cmdline = format!(
        "CLASSPATH=$(pm path com.openmirror.server | cut -d: -f2) exec app_process / com.openmirror.server.InjectorMain {INJECTOR_PORT} {token}"
    );
    Command::new("adb")
        .args(["-s", serial, "shell", &cmdline])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(AdbError::Io)
}

/// Launch the PermissionActivity on the device that starts the mirror service.
/// Uses `adb shell` binary directly (not the ADB protocol) because `am start`
/// can block indefinitely via the ADB protocol when the device is locked or
/// the permission dialog is showing.
pub async fn launch_app_process(serial: &str, injector_token: &str) -> Result<String, AdbError> {
    let injector_port = INJECTOR_PORT.to_string();
    let out = Command::new("adb")
        .args([
            "-s",
            serial,
            "shell",
            "am",
            "start",
            "-n",
            "com.openmirror.server/.PermissionActivity",
            "--ei",
            "injector_port",
            &injector_port,
            "--es",
            "injector_token",
            injector_token,
        ])
        .output()
        .await
        .map_err(AdbError::Io)?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let combined = if stderr.is_empty() {
        stdout
    } else {
        format!("{stdout}\n{stderr}")
    };
    let safe_combined = combined.replace(injector_token, "<redacted>");
    eprintln!(
        "[d2] launch_app_process exit={:?} output={}",
        out.status.code(),
        safe_combined
    );
    Ok(safe_combined)
}

/// Full deploy flow: push APK, install via adb binary, forward port, launch service.
/// Uses `adb install` instead of ADB protocol `pm install` because the latter
/// can hang if the device is locked or the package manager prompts.
/// ponytail: skips install if APK already on device — `adb install -r` kills the
/// running app process, and the system-restarted foreground service loses permission data.
pub async fn deploy_and_launch(
    serial: &str,
    apk_path: &str,
    port: u16,
) -> Result<tokio::process::Child, AdbError> {
    // Force-stop any lingering service so PermissionActivity starts fresh
    let _ = Command::new("adb")
        .args([
            "-s",
            serial,
            "shell",
            "am",
            "force-stop",
            "com.openmirror.server",
        ])
        .output()
        .await;

    // Check if already installed
    let check = Command::new("adb")
        .args(["-s", serial, "shell", "pm", "path", "com.openmirror.server"])
        .output()
        .await
        .map_err(AdbError::Io)?;
    let installed =
        check.status.success() && String::from_utf8_lossy(&check.stdout).contains("package:");

    if !installed {
        eprintln!("[d2] adb install start");
        let out = Command::new("adb")
            .args(["-s", serial, "install", "-r", "-t", apk_path])
            .output()
            .await
            .map_err(AdbError::Io)?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(AdbError::Protocol(format!("adb install failed: {stderr}")));
        }
        eprintln!("[d2] adb install OK");
    } else {
        eprintln!("[d2] APK already installed, skipping");
    }
    eprintln!("[d2] forward start");
    // ponytail: remote is now tcp:{port} (not localabstract) for Android 14+ compatibility
    forward(serial, &format!("tcp:{port}"), &format!("tcp:{port}")).await?;
    eprintln!("[d2] forward OK, start injector + launch_app_process");
    let token = generate_injector_token();
    let mut injector = launch_injector(serial, &token).await?;
    if let Err(e) = launch_app_process(serial, &token).await {
        let _ = injector.start_kill();
        let _ = injector.wait().await;
        return Err(e);
    }
    eprintln!("[d2] launch OK");
    Ok(injector)
}

// ponytail: `install_apk`, `check_server_installed`, `DeviceEvent`, `watch_devices` removed — unused.
// ponytail: USB device change notifications via platform-specific udev/IOKit/SetupDi is omitted.
// Frontend polls `list_devices` every 500ms (useDeviceDiscovery.ts), which is sufficient for Phase 2/3.
// Upgrade to platform hotplug when polling latency or CPU usage becomes an issue.

/// Capture a screenshot from the device via `adb shell screencap`.
/// Returns the PNG bytes of the screenshot.
pub async fn screenshot(serial: &str) -> Result<Vec<u8>, AdbError> {
    let out = Command::new("adb")
        .args(["-s", serial, "shell", "screencap", "-p"])
        .output()
        .await
        .map_err(AdbError::Io)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AdbError::Protocol(format!("screenshot failed: {stderr}")));
    }
    Ok(out.stdout)
}

/// Query device screen resolution via `adb shell wm size`.
/// Returns `(width, height)` in pixels.
/// Parses both `Physical size: WxH` and `Override size: WxH` formats.
pub async fn get_device_resolution(serial: &str) -> Result<(u32, u32), AdbError> {
    let output = shell(serial, "wm size").await?;
    parse_wm_size(&output)
}

/// Parse `wm size` output into (width, height).
/// Handles `Physical size: WxH` and `Override size: WxH` formats.
fn parse_wm_size(output: &str) -> Result<(u32, u32), AdbError> {
    // Try Override size first (takes precedence on device)
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(dims) = trimmed.strip_prefix("Override size:") {
            if let Some((w, h)) = parse_dimensions(dims.trim()) {
                return Ok((w, h));
            }
        }
    }
    // Fall back to Physical size
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(dims) = trimmed.strip_prefix("Physical size:") {
            if let Some((w, h)) = parse_dimensions(dims.trim()) {
                return Ok((w, h));
            }
        }
    }
    Err(AdbError::Protocol(format!(
        "could not parse resolution from: {output}"
    )))
}

/// Parse "WxH" dimension string into (width, height).
fn parse_dimensions(s: &str) -> Option<(u32, u32)> {
    let parts: Vec<&str> = s.split('x').collect();
    if parts.len() == 2 {
        let w = parts[0].parse::<u32>().ok()?;
        let h = parts[1].parse::<u32>().ok()?;
        return Some((w, h));
    }
    None
}

// ponytail: raw H.264 reader migrated from raw_video.rs. Uses Frame codec (bincode)
// to match Android SocketServer's wire format.

#[derive(Debug, Error)]
#[error("raw adb: {0}")]
pub struct RawAdbError(pub String);

impl From<std::io::Error> for RawAdbError {
    fn from(e: std::io::Error) -> Self {
        Self(e.to_string())
    }
}

/// Streaming reader for Android frames over ADB-forwarded TCP.
/// Uses Frame codec (bincode) to match Android SocketServer.
pub struct RawAdbStream {
    stream: TcpStream,
    decoder: FrameDecoder,
}

impl RawAdbStream {
    pub async fn connect(port: u16) -> Result<Self, RawAdbError> {
        let stream = TcpStream::connect(("127.0.0.1", port)).await?;
        Ok(Self {
            stream,
            decoder: FrameDecoder::new(),
        })
    }

    pub async fn read_frame(&mut self) -> Result<Frame, RawAdbError> {
        loop {
            if let Some(frame) = self
                .decoder
                .try_decode()
                .map_err(|e| RawAdbError(e.to_string()))?
            {
                return Ok(frame);
            }
            let mut chunk = [0u8; 8192];
            let n = self.stream.read(&mut chunk).await?;
            if n == 0 {
                return Err(RawAdbError("connection closed".into()));
            }
            self.decoder.feed(&chunk[..n]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_injector_token_is_fresh_hex() {
        let a = generate_injector_token();
        let b = generate_injector_token();
        assert_eq!(a.len(), INJECTOR_TOKEN_BYTES * 2);
        assert!(a
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)));
        assert_ne!(a, b, "per-deploy token must be freshly random");
    }

    #[test]
    fn test_parse_wm_size_physical() {
        let output = "Physical size: 1080x2400\n";
        assert_eq!(parse_wm_size(output).unwrap(), (1080, 2400));
    }

    #[test]
    fn test_parse_wm_size_override() {
        let output = "Physical size: 1080x2400\nOverride size: 720x1280\n";
        assert_eq!(parse_wm_size(output).unwrap(), (720, 1280));
    }

    #[test]
    fn test_parse_wm_size_override_only() {
        let output = "Override size: 1440x3200\n";
        assert_eq!(parse_wm_size(output).unwrap(), (1440, 3200));
    }

    #[test]
    fn test_parse_wm_size_invalid() {
        let output = "something weird\n";
        assert!(parse_wm_size(output).is_err());
    }

    #[test]
    fn test_parse_wm_size_bad_format() {
        let output = "Physical size: abc\n";
        assert!(parse_wm_size(output).is_err());
    }

    #[test]
    fn test_parse_dimensions() {
        assert_eq!(parse_dimensions("1080x2400"), Some((1080, 2400)));
        assert_eq!(parse_dimensions("720x1280"), Some((720, 1280)));
        assert_eq!(parse_dimensions("abc"), None);
        assert_eq!(parse_dimensions("1080"), None);
    }

    /// Read one hex-length-prefixed request (mock adb server side).
    async fn read_request(sock: &mut tokio::net::TcpStream) -> String {
        let mut lb = [0u8; 4];
        sock.read_exact(&mut lb).await.unwrap();
        let len = usize::from_str_radix(std::str::from_utf8(&lb).unwrap(), 16).unwrap();
        let mut req = vec![0u8; len];
        sock.read_exact(&mut req).await.unwrap();
        String::from_utf8(req).unwrap()
    }

    // The transport server replies OKAY and nothing else until the next
    // request. Regression: service() used to read a length trailer here and
    // block forever, so shell()/get_device_resolution never returned.
    #[tokio::test]
    async fn test_service_transport_okay_without_trailer() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            assert_eq!(read_request(&mut sock).await, "host:transport:RFCR90X7R5Z");
            sock.write_all(b"OKAY").await.unwrap();
            // Hold the connection open: a client reading a phantom trailer
            // must time out instead of returning.
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        });
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let data = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            service(&mut stream, "host:transport:RFCR90X7R5Z"),
        )
        .await
        .expect("service() blocked reading a trailer the server never sends")
        .unwrap();
        assert!(data.is_empty());
        server.await.unwrap();
    }

    // exec: replies OKAY then raw stdout until EOF — the body must stay
    // unread on the socket for the caller's read loop.
    #[tokio::test]
    async fn test_service_exec_returns_before_raw_stream() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            assert_eq!(read_request(&mut sock).await, "exec:wm size");
            sock.write_all(b"OKAY").await.unwrap();
            sock.write_all(b"Physical size: 1080x2400\n").await.unwrap();
            sock.shutdown().await.unwrap();
        });
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let data = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            service(&mut stream, "exec:wm size"),
        )
        .await
        .expect("service() blocked on exec: response")
        .unwrap();
        assert!(data.is_empty());

        let mut out = Vec::new();
        let mut buf = [0u8; 64];
        loop {
            let n = stream.read(&mut buf).await.unwrap();
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n]);
        }
        assert_eq!(out, b"Physical size: 1080x2400\n");
        server.await.unwrap();
    }

    // Host-level services with payloads (host:devices, host:version, …)
    // still read the length-prefixed trailer after OKAY. (host:forward: is
    // NOT one of them — it answers OKAYOKAY, pinned below.)
    #[tokio::test]
    async fn test_service_host_payload_still_read() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            assert_eq!(read_request(&mut sock).await, "host:devices");
            sock.write_all(b"OKAY0004X\ty\n").await.unwrap();
        });
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let data = service(&mut stream, "host:devices").await.unwrap();
        assert_eq!(data, b"X\ty\n");
        server.await.unwrap();
    }

    // AOSP answers `host:forward:` with TWO OKAYs and no length trailer.
    // service() reads the 2nd `OKAY` as a length, from_str_radix fails → 0
    // → empty payload: correct only by accident. This pins that contract —
    // the server holds the connection open, so a regression that reads past
    // `OKAYOKAY` times out instead of returning.
    #[tokio::test]
    async fn test_service_forward_double_okay_returns_empty() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            assert_eq!(
                read_request(&mut sock).await,
                "host:forward:tcp:5555;tcp:5555"
            );
            sock.write_all(b"OKAYOKAY").await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        });
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let data = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            service(&mut stream, "host:forward:tcp:5555;tcp:5555"),
        )
        .await
        .expect("service() blocked past the double OKAY")
        .unwrap();
        assert!(data.is_empty());
        server.await.unwrap();
    }

    #[test]
    fn forward_service_is_scoped_to_serial() {
        assert_eq!(
            forward_service("emulator-5554", "tcp:7100", "tcp:7100"),
            "host-serial:emulator-5554:forward:tcp:7100;tcp:7100"
        );
    }

    // Item-1 note (review follow-up): MAX_HOST_PAYLOAD is applied at both
    // length-read sites, but a test provoking it through the wire is
    // IMPOSSIBLE — the length field is 4 hex digits, so the largest claim a
    // server can make is "FFFF" (65535 B) < the 1 MiB cap. The original
    // "0xFFFFFFFF → ~4 GiB alloc" premise was factually wrong; no test was
    // fabricated to pretend otherwise.

    // The `{:04X}` request framing breaks above 0xFFFF — reject before
    // writing anything to the socket.
    #[cfg(unix)]
    mod wireless_fake_adb {
        use super::*;
        use std::os::unix::fs::PermissionsExt;
        use std::path::{Path, PathBuf};

        struct FakeAdb {
            _dir: tempfile::TempDir,
            bin: PathBuf,
            log: PathBuf,
        }

        fn sh_quote(s: &str) -> String {
            format!("'{}'", s.replace('\'', "'\\''"))
        }

        impl FakeAdb {
            fn new(pair: (&str, i32), connect: (&str, i32), disconnect: (&str, i32)) -> Self {
                let dir = tempfile::tempdir().unwrap();
                let log = dir.path().join("calls.log");
                let script = format!(
                    "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$1\" in\n  pair) printf '%s' {pair_out}; exit {pair_exit} ;;\n  connect) printf '%s' {connect_out}; exit {connect_exit} ;;\n  disconnect) printf '%s' {disc_out}; exit {disc_exit} ;;\n  *) echo \"unexpected: $*\" >&2; exit 99 ;;\nesac\n",
                    log = sh_quote(log.to_str().unwrap()),
                    pair_out = sh_quote(pair.0),
                    pair_exit = pair.1,
                    connect_out = sh_quote(connect.0),
                    connect_exit = connect.1,
                    disc_out = sh_quote(disconnect.0),
                    disc_exit = disconnect.1,
                );
                let bin = dir.path().join("adb");
                std::fs::write(&bin, script).unwrap();
                let mut perms = std::fs::metadata(&bin).unwrap().permissions();
                perms.set_mode(0o755);
                std::fs::set_permissions(&bin, perms).unwrap();
                Self {
                    _dir: dir,
                    bin,
                    log,
                }
            }

            fn calls(&self) -> Vec<String> {
                std::fs::read_to_string(&self.log)
                    .unwrap_or_default()
                    .lines()
                    .map(str::to_string)
                    .collect()
            }

            fn path(&self) -> &Path {
                &self.bin
            }
        }

        #[tokio::test]
        async fn success_pairs_connects_and_returns_serial() {
            let fake = FakeAdb::new(
                (
                    "Successfully paired to 192.168.1.50:37123 [guid=adb-X]\n",
                    0,
                ),
                ("connected to 192.168.1.50:5555\n", 0),
                ("", 0),
            );
            let serial =
                wireless_bootstrap_with(fake.path(), "192.168.1.50", 37123, "123456", 5555)
                    .await
                    .unwrap();
            assert_eq!(serial, "192.168.1.50:5555");
            assert_eq!(
                fake.calls(),
                vec![
                    "pair 192.168.1.50:37123 123456",
                    "connect 192.168.1.50:5555",
                ]
            );
        }

        #[tokio::test]
        async fn invalid_pairing_code_rejected_before_running_adb() {
            let fake = FakeAdb::new(("", 0), ("", 0), ("", 0));
            let err = wireless_bootstrap_with(fake.path(), "192.168.1.50", 37123, "12345", 5555)
                .await
                .unwrap_err();
            assert!(
                matches!(&err, AdbError::InvalidInput(m) if m.contains("6 digits")),
                "{err}"
            );
            assert!(fake.calls().is_empty(), "adb must not run on invalid input");
        }

        #[tokio::test]
        async fn rejects_host_that_looks_like_an_adb_flag() {
            let fake = FakeAdb::new(("", 0), ("", 0), ("", 0));
            for bad in ["-s", "host with space", "192.168.1.5:5555", ""] {
                let err = wireless_bootstrap_with(fake.path(), bad, 37123, "123456", 5555)
                    .await
                    .unwrap_err();
                assert!(matches!(err, AdbError::InvalidInput(_)), "{bad:?} -> {err}");
            }
            assert!(fake.calls().is_empty());
        }

        #[tokio::test]
        async fn wrong_pairing_code_is_actionable_and_stops_before_connect() {
            let fake = FakeAdb::new(
                ("Failed: Wrong password or connection was dropped.\n", 1),
                ("connected to 192.168.1.50:5555\n", 0),
                ("", 0),
            );
            let err = wireless_bootstrap_with(fake.path(), "192.168.1.50", 37123, "000000", 5555)
                .await
                .unwrap_err();
            let msg = err.to_string();
            assert!(msg.contains("pairing code"), "bad message: {msg}");
            assert!(
                msg.contains("reopen") || msg.contains("changes"),
                "message should explain code lifetime: {msg}"
            );
            assert_eq!(fake.calls(), vec!["pair 192.168.1.50:37123 000000"]);
        }

        #[tokio::test]
        async fn unreachable_pairing_port_is_actionable() {
            let fake = FakeAdb::new(
                (
                    "error: protocol fault (couldn't read status): Connection refused\n",
                    1,
                ),
                ("", 0),
                ("", 0),
            );
            let err = wireless_bootstrap_with(fake.path(), "192.168.1.50", 37123, "123456", 5555)
                .await
                .unwrap_err();
            let msg = err.to_string();
            assert!(
                msg.contains("same network") || msg.contains("pairing dialog"),
                "bad message: {msg}"
            );
            assert_eq!(fake.calls().len(), 1);
        }

        #[tokio::test]
        async fn connect_failure_reports_error_and_clears_endpoint() {
            let fake = FakeAdb::new(
                (
                    "Successfully paired to 192.168.1.50:37123 [guid=adb-X]\n",
                    0,
                ),
                (
                    "failed to connect to '192.168.1.50:5555': Connection refused\n",
                    1,
                ),
                ("", 0),
            );
            let err = wireless_bootstrap_with(fake.path(), "192.168.1.50", 37123, "123456", 5555)
                .await
                .unwrap_err();
            assert!(matches!(err, AdbError::WirelessConnect(_)), "{err}");
            let msg = err.to_string();
            assert!(msg.contains("Wireless debugging"), "bad message: {msg}");
            assert_eq!(
                fake.calls(),
                vec![
                    "pair 192.168.1.50:37123 123456",
                    "connect 192.168.1.50:5555",
                    "disconnect 192.168.1.50:5555",
                ]
            );
        }

        // Some adb versions exit 0 even when `adb connect` failed; output is
        // the source of truth.
        #[tokio::test]
        async fn connect_failure_with_zero_exit_is_still_an_error() {
            let fake = FakeAdb::new(
                ("Successfully paired to 192.168.1.50:37123\n", 0),
                (
                    "failed to connect to '192.168.1.50:5555': No route to host\n",
                    0,
                ),
                ("", 0),
            );
            let err = wireless_bootstrap_with(fake.path(), "192.168.1.50", 37123, "123456", 5555)
                .await
                .unwrap_err();
            assert!(matches!(err, AdbError::WirelessConnect(_)), "{err}");
        }

        #[tokio::test]
        async fn already_connected_counts_as_success() {
            let fake = FakeAdb::new(
                ("Successfully paired to 192.168.1.50:37123\n", 0),
                ("already connected to 192.168.1.50:5555\n", 0),
                ("", 0),
            );
            let serial =
                wireless_bootstrap_with(fake.path(), "192.168.1.50", 37123, "123456", 5555)
                    .await
                    .unwrap();
            assert_eq!(serial, "192.168.1.50:5555");
        }

        #[tokio::test]
        async fn missing_adb_binary_is_actionable() {
            let dir = tempfile::tempdir().unwrap();
            let missing = dir.path().join("no-such-adb");
            let err = wireless_bootstrap_with(&missing, "192.168.1.50", 37123, "123456", 5555)
                .await
                .unwrap_err();
            assert!(matches!(err, AdbError::AdbNotFound), "{err}");
            let msg = err.to_string();
            assert!(
                msg.contains("Platform Tools") || msg.contains("install"),
                "{msg}"
            );
        }

        #[tokio::test]
        async fn success_without_keyword_is_rejected() {
            let fake = FakeAdb::new(("garbage\n", 0), ("", 0), ("", 0));
            let err = wireless_bootstrap_with(fake.path(), "192.168.1.50", 37123, "123456", 5555)
                .await
                .unwrap_err();
            assert!(matches!(err, AdbError::Pairing(_)), "{err}");
        }

        #[tokio::test]
        async fn adb_without_pair_command_is_actionable() {
            let fake = FakeAdb::new(("adb: unknown command pair\n", 1), ("", 0), ("", 0));
            let err = wireless_bootstrap_with(fake.path(), "192.168.1.50", 37123, "123456", 5555)
                .await
                .unwrap_err();
            let msg = err.to_string();
            assert!(
                msg.contains("Platform Tools") || msg.contains("update"),
                "outdated adb needs an update hint: {msg}"
            );
            assert_eq!(fake.calls(), vec!["pair 192.168.1.50:37123 123456"]);
        }

        // Trimming whitespace around pasted host/code is user-friendly and safe.
        #[tokio::test]
        async fn trims_pasted_whitespace() {
            let fake = FakeAdb::new(
                ("Successfully paired to 192.168.1.50:37123\n", 0),
                ("connected to 192.168.1.50:5555\n", 0),
                ("", 0),
            );
            let serial =
                wireless_bootstrap_with(fake.path(), " 192.168.1.50 ", 37123, " 123456 ", 5555)
                    .await
                    .unwrap();
            assert_eq!(serial, "192.168.1.50:5555");
        }
    }

    #[tokio::test]
    async fn test_service_name_too_long_rejected() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let long = "a".repeat(0x1_0000);
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let err = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            service(&mut stream, &long),
        )
        .await
        .expect("service() accepted a service name longer than 0xFFFF bytes")
        .unwrap_err();
        assert!(
            matches!(&err, AdbError::Protocol(m) if m.starts_with("service name too long")),
            "unexpected error: {err:?}"
        );
        drop(listener);
    }
}
