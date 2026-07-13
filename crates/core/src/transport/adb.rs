use serde::Serialize;
use std::fmt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::Command;

const ADB_SERVER_PORT: u16 = 5037;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdbDevice {
    pub serial: String,
    pub state: String,
}

#[derive(Debug)]
pub enum AdbError {
    Connection(String),
    Protocol(String),
    Io(std::io::Error),
}

impl fmt::Display for AdbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connection(msg) => write!(f, "adb connection failed: {msg}"),
            Self::Protocol(msg) => write!(f, "adb protocol error: {msg}"),
            Self::Io(e) => write!(f, "adb io error: {e}"),
        }
    }
}

impl std::error::Error for AdbError {}

impl From<std::io::Error> for AdbError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Low-level service request: connect to ADB server, send hex-length + payload,
/// read OKAY/FAIL response, return the payload.
async fn service(stream: &mut TcpStream, svc: &str) -> Result<Vec<u8>, AdbError> {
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
    let mut lb = [0u8; 4];
    stream.read_exact(&mut lb).await?;
    let len =
        u32::from_str_radix(std::str::from_utf8(&lb).unwrap_or("0000"), 16).unwrap_or(0) as usize;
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
/// ponytail: `shell:` variant available if interactive shell needed later.
pub async fn shell(serial: &str, command: &str) -> Result<String, AdbError> {
    let mut conn = AdbConn::connect().await?;
    conn.send(&format!("host:transport:{serial}")).await?;
    conn.send(&format!("exec:{command}")).await?;

    let mut stdout = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = conn.stream.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        stdout.extend_from_slice(&buf[..n]);
    }
    Ok(String::from_utf8_lossy(&stdout).to_string())
}

/// Forward a local port to a device socket. Host-level command, no transport needed.
pub async fn forward(local: &str, remote: &str) -> Result<(), AdbError> {
    let mut conn = AdbConn::connect().await?;
    conn.send(&format!("host:forward:{local};{remote}")).await?;
    Ok(())
}

/// Launch the PermissionActivity on the device that starts the mirror service.
/// Uses `adb shell` binary directly (not the ADB protocol) because `am start`
/// can block indefinitely via the ADB protocol when the device is locked or
/// the permission dialog is showing.
pub async fn launch_app_process(serial: &str) -> Result<String, AdbError> {
    let out = Command::new("adb")
        .args([
            "-s",
            serial,
            "shell",
            "am",
            "start",
            "-n",
            "com.openmirror.server/.PermissionActivity",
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
    eprintln!(
        "[d2] launch_app_process exit={:?} output={}",
        out.status.code(),
        combined
    );
    Ok(combined)
}

/// Push a local file to the device via `adb push`.
pub async fn push_file(serial: &str, local: &str, remote: &str) -> Result<(), AdbError> {
    let out = Command::new("adb")
        .args(["-s", serial, "push", local, remote])
        .output()
        .await
        .map_err(AdbError::Io)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AdbError::Protocol(format!("adb push failed: {stderr}")));
    }
    Ok(())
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
) -> Result<String, AdbError> {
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
    forward(&format!("tcp:{port}"), &format!("tcp:{port}")).await?;
    eprintln!("[d2] forward OK, launch_app_process");
    let out = launch_app_process(serial).await?;
    eprintln!("[d2] launch OK");
    Ok(out)
}

/// Deploy companion APK for WiFi mirroring.
/// Checks if already installed, installs if not, starts the companion app.
pub async fn deploy_companion(
    serial: &str,
    apk_path: &str,
) -> Result<String, AdbError> {
    // Force-stop any lingering companion
    let _ = Command::new("adb")
        .args([
            "-s", serial, "shell", "am", "force-stop", "com.openmirror.companion",
        ])
        .output()
        .await;

    // Check if already installed
    let check = Command::new("adb")
        .args(["-s", serial, "shell", "pm", "path", "com.openmirror.companion"])
        .output()
        .await
        .map_err(AdbError::Io)?;
    let installed = check.status.success()
        && String::from_utf8_lossy(&check.stdout).contains("package:");

    if !installed {
        let out = Command::new("adb")
            .args(["-s", serial, "install", "-r", "-t", apk_path])
            .output()
            .await
            .map_err(AdbError::Io)?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(AdbError::Protocol(format!("companion install failed: {stderr}")));
        }
    }

    // Launch companion app
    let out = Command::new("adb")
        .args([
            "-s", serial, "shell", "am", "start",
            "-n", "com.openmirror.companion/.MainActivity",
        ])
        .output()
        .await
        .map_err(AdbError::Io)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AdbError::Protocol(format!("companion launch failed: {stderr}")));
    }
    Ok("companion deployed and launched".into())
}

// ponytail: `install_apk`, `check_server_installed`, `DeviceEvent`, `watch_devices` removed — unused.
// ponytail: USB device change notifications via platform-specific udev/IOKit/SetupDi is omitted.
// Frontend polls `list_devices` every 500ms (useDeviceDiscovery.ts), which is sufficient for Phase 2/3.
// Upgrade to platform hotplug when polling latency or CPU usage becomes an issue.

/// Inject a touch event via `adb shell input tap`.
pub async fn input_tap(serial: &str, x: f32, y: f32) -> Result<(), AdbError> {
    let out = Command::new("adb")
        .args([
            "-s",
            serial,
            "shell",
            "input",
            "tap",
            &format!("{}", x as i32),
            &format!("{}", y as i32),
        ])
        .output()
        .await
        .map_err(AdbError::Io)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AdbError::Protocol(format!("input tap failed: {stderr}")));
    }
    Ok(())
}

/// Inject a key event via `adb shell input keyevent`.
pub async fn input_keyevent(serial: &str, keycode: u32) -> Result<(), AdbError> {
    let out = Command::new("adb")
        .args([
            "-s",
            serial,
            "shell",
            "input",
            "keyevent",
            &keycode.to_string(),
        ])
        .output()
        .await
        .map_err(AdbError::Io)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AdbError::Protocol(format!(
            "input keyevent failed: {stderr}"
        )));
    }
    Ok(())
}

/// Inject a swipe (scroll) event via `adb shell input swipe`.
pub async fn input_swipe(
    serial: &str,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    duration_ms: u32,
) -> Result<(), AdbError> {
    let out = Command::new("adb")
        .args([
            "-s",
            serial,
            "shell",
            "input",
            "swipe",
            &format!("{}", x1 as i32),
            &format!("{}", y1 as i32),
            &format!("{}", x2 as i32),
            &format!("{}", y2 as i32),
            &duration_ms.to_string(),
        ])
        .output()
        .await
        .map_err(AdbError::Io)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AdbError::Protocol(format!("input swipe failed: {stderr}")));
    }
    Ok(())
}

/// Set device rotation via `adb shell settings put system user_rotation`.
/// rotation: 0 = portrait, 1 = landscape, 2 = reverse portrait, 3 = reverse landscape
pub async fn set_rotation(serial: &str, rotation: i32) -> Result<(), AdbError> {
    let out = Command::new("adb")
        .args([
            "-s",
            serial,
            "shell",
            "settings",
            "put",
            "system",
            "user_rotation",
            &rotation.to_string(),
        ])
        .output()
        .await
        .map_err(AdbError::Io)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AdbError::Protocol(format!("set rotation failed: {stderr}")));
    }
    Ok(())
}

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

#[cfg(test)]
mod tests {
    use super::*;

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
}
