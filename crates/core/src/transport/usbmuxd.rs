use std::collections::HashMap;
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

use crate::error::TransportError;

/// usbmuxd protocol constants
const USBMUXD_HEADER_SIZE: usize = 16;
const USBMUXD_VERSION: u32 = 1;
const RESULT_OK: u32 = 0;

/// usbmuxd message types
#[repr(u32)]
enum MessageType {
    Result = 1,
    Connect = 2,
    Listen = 3,
    DeviceAdd = 4,
    DeviceRemove = 5,
}

/// usbmuxd device info
#[derive(Debug, Clone)]
pub struct UsbmuxDevice {
    pub device_id: u32,
    pub product_id: u32,
    pub usb_device_address: u32,
    pub serial: String,
    pub padding: u16,
    pub location: u32,
}

/// usbmuxd protocol client for iOS device discovery and connection
pub struct UsbmuxdClient {
    socket_path: PathBuf,
    stream: Option<UnixStream>,
    /// Connection timeout in seconds
    connect_timeout: u64,
    /// Keepalive interval in seconds (0 = disabled)
    keepalive_interval: u64,
    /// Pairing records (device_id -> pair_record)
    pair_records: HashMap<u32, Vec<u8>>,
}

impl UsbmuxdClient {
    /// Create a new usbmuxd client
    pub fn new() -> Self {
        let socket_path = Self::find_socket_path();

        Self {
            socket_path,
            stream: None,
            connect_timeout: 5,
            keepalive_interval: 30,
            pair_records: HashMap::new(),
        }
    }

    /// Find the usbmuxd socket path based on platform
    fn find_socket_path() -> PathBuf {
        if cfg!(target_os = "macos") {
            // macOS: System usbmuxd (ships with Xcode)
            let system_path = PathBuf::from("/var/run/usbmuxd");
            if system_path.exists() {
                return system_path;
            }

            // Fallback: libimobiledevice binaries
            let homebrew_path = PathBuf::from("/usr/local/var/run/usbmuxd");
            if homebrew_path.exists() {
                return homebrew_path;
            }

            let home = dirs::home_dir().unwrap_or_default();
            let home_path = home.join(".usbmuxd").join("usbmuxd.socket");
            if home_path.exists() {
                return home_path;
            }

            // Default to system path
            system_path
        } else if cfg!(target_os = "linux") {
            // Linux: Depends on usbmuxd system package
            PathBuf::from("/var/run/usbmuxd")
        } else if cfg!(target_os = "windows") {
            // Windows: Uses Apple Mobile Device Support driver
            // Socket is accessed via libimobiledevice or bundled iproxy
            PathBuf::from("\\\\.\\pipe\\usbmuxd")
        } else {
            PathBuf::from("/var/run/usbmuxd")
        }
    }

    /// Set connection timeout in seconds
    pub fn with_connect_timeout(mut self, seconds: u64) -> Self {
        self.connect_timeout = seconds;
        self
    }

    /// Set keepalive interval in seconds (0 to disable)
    pub fn with_keepalive(mut self, interval: u64) -> Self {
        self.keepalive_interval = interval;
        self
    }

    /// Connect to usbmuxd daemon
    pub async fn connect(&mut self) -> Result<(), TransportError> {
        use std::time::Duration;
        use tokio::time::timeout;

        let stream = timeout(
            Duration::from_secs(self.connect_timeout),
            UnixStream::connect(&self.socket_path),
        )
        .await
        .map_err(|_| {
            TransportError::Connection(format!(
                "usbmuxd connect timeout after {}s",
                self.connect_timeout
            ))
        })?
        .map_err(|e| TransportError::Connection(format!("usbmuxd connect: {e}")))?;

        self.stream = Some(stream);
        Ok(())
    }

    /// List connected iOS devices
    pub async fn list_devices(&mut self) -> Result<Vec<UsbmuxDevice>, TransportError> {
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| TransportError::Connection("Not connected".into()))?;

        // Send LISTEN message
        let header = UsbmuxdHeader {
            version: USBMUXD_VERSION,
            message_type: MessageType::Listen as u32,
            tag: 1,
            body_length: 0,
        };

        stream
            .write_all(&header.to_bytes())
            .await
            .map_err(|e| TransportError::Connection(format!("usbmuxd write: {e}")))?;

        let mut devices = Vec::new();

        // Read responses
        loop {
            let mut header_buf = [0u8; USBMUXD_HEADER_SIZE];
            match stream.read_exact(&mut header_buf).await {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(e) => return Err(TransportError::Connection(format!("usbmuxd read: {e}"))),
            }

            let header = UsbmuxdHeader::from_bytes(&header_buf);
            // ponytail: copy packed struct fields to avoid UB from unaligned references
            let msg_type = header.message_type;
            let body_len = header.body_length as usize;

            match msg_type {
                t if t == MessageType::DeviceAdd as u32 => {
                    let mut body = vec![0u8; body_len];
                    stream
                        .read_exact(&mut body)
                        .await
                        .map_err(|e| TransportError::Connection(format!("usbmuxd body: {e}")))?;

                    if let Some(device) = parse_device_add(&body) {
                        devices.push(device);
                    }
                }
                t if t == MessageType::DeviceRemove as u32 => {
                    let mut body = vec![0u8; body_len];
                    stream
                        .read_exact(&mut body)
                        .await
                        .map_err(|e| TransportError::Connection(format!("usbmuxd body: {e}")))?;
                }
                t if t == MessageType::Result as u32 => {
                    let mut body = vec![0u8; body_len];
                    stream
                        .read_exact(&mut body)
                        .await
                        .map_err(|e| TransportError::Connection(format!("usbmuxd body: {e}")))?;

                    if body.len() >= 4 {
                        let result = u32::from_le_bytes([body[0], body[1], body[2], body[3]]);
                        if result != RESULT_OK {
                            return Err(TransportError::Connection(format!(
                                "usbmuxd error: {result}"
                            )));
                        }
                    }
                }
                _ => {
                    let mut body = vec![0u8; body_len];
                    stream
                        .read_exact(&mut body)
                        .await
                        .map_err(|e| TransportError::Connection(format!("usbmuxd body: {e}")))?;
                }
            }
        }

        Ok(devices)
    }

    /// Connect to a specific device's service.
    /// Takes ownership of the usbmuxd control stream — after this call,
    /// the returned stream IS the raw device connection.
    /// Callers must reconnect to usbmuxd for subsequent operations.
    pub async fn connect_to_device(
        &mut self,
        device_id: u32,
        port: u16,
    ) -> Result<UnixStream, TransportError> {
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| TransportError::Connection("Not connected".into()))?;

        let header = UsbmuxdHeader {
            version: USBMUXD_VERSION,
            message_type: MessageType::Connect as u32,
            tag: 2,
            body_length: std::mem::size_of::<UsbmuxdConnectBody>() as u32,
        };

        let body = UsbmuxdConnectBody {
            device_id,
            port: port.to_le(),
            reserved: 0,
        };

        stream
            .write_all(&header.to_bytes())
            .await
            .map_err(|e| TransportError::Connection(format!("usbmuxd write: {e}")))?;
        stream
            .write_all(&body.to_bytes())
            .await
            .map_err(|e| TransportError::Connection(format!("usbmuxd body: {e}")))?;

        // Read response
        let mut header_buf = [0u8; USBMUXD_HEADER_SIZE];
        stream
            .read_exact(&mut header_buf)
            .await
            .map_err(|e| TransportError::Connection(format!("usbmuxd read: {e}")))?;

        let header = UsbmuxdHeader::from_bytes(&header_buf);
        let mut body_buf = vec![0u8; header.body_length as usize];
        stream
            .read_exact(&mut body_buf)
            .await
            .map_err(|e| TransportError::Connection(format!("usbmuxd body: {e}")))?;

        if header.message_type == MessageType::Result as u32 && body_buf.len() >= 4 {
            let result = u32::from_le_bytes([body_buf[0], body_buf[1], body_buf[2], body_buf[3]]);
            if result != RESULT_OK {
                return Err(TransportError::Connection(format!(
                    "usbmuxd connect failed: {result}"
                )));
            }
        }

        // After CONNECT succeeds, the usbmuxd socket IS the raw device connection.
        // Take it out so callers own the device connection directly.
        self.stream
            .take()
            .ok_or_else(|| TransportError::Connection("Stream lost".into()))
    }

    /// Forward a local TCP port to a device port over USB.
    /// This is the equivalent of `iproxy <device_port> <local_port>`.
    pub async fn port_forward(
        &mut self,
        device_id: u32,
        device_port: u16,
        local_port: u16,
    ) -> Result<(), TransportError> {
        use tokio::io::copy_bidirectional;
        use tokio::net::TcpListener;

        let listener = TcpListener::bind(format!("127.0.0.1:{local_port}"))
            .await
            .map_err(|e| TransportError::Connection(format!("bind local port: {e}")))?;

        tracing::info!("[usbmuxd] port forward: localhost:{local_port} -> device:{device_port}");

        loop {
            let (mut local_stream, _) = listener
                .accept()
                .await
                .map_err(|e| TransportError::Connection(format!("accept: {e}")))?;

            // Reconnect to usbmuxd for each forwarded connection
            self.connect().await?;
            let device_stream = self.connect_to_device(device_id, device_port).await?;
            let mut device_stream = device_stream;

            tokio::spawn(async move {
                if let Err(e) = copy_bidirectional(&mut local_stream, &mut device_stream).await {
                    tracing::warn!("[usbmuxd] port forward error: {e}");
                }
            });
        }
    }

    /// Perform plist/lockdownd handshake with a device.
    /// This establishes trust pairing for iOS devices.
    pub async fn plist_handshake(&mut self, device_id: u32) -> Result<(), TransportError> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        // Connect to lockdownd service (port 62078)
        let stream = self.connect_to_device(device_id, 62078).await?;
        let mut stream = tokio::io::BufStream::new(stream);

        // Send Hello message
        let hello = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>Msg</key>\n\t<string>DLSTART</string>\n</dict>\n</plist>\n";
        stream
            .write_all(hello)
            .await
            .map_err(|e| TransportError::Connection(format!("lockdownd write hello: {e}")))?;

        // Read response
        let mut response = vec![0u8; 4096];
        let n = stream
            .read(&mut response)
            .await
            .map_err(|e| TransportError::Connection(format!("lockdownd read: {e}")))?;

        tracing::info!("[usbmuxd] lockdownd handshake: received {} bytes", n);

        // Parse plist response and check for trust dialog
        let response_str = String::from_utf8_lossy(&response[..n]);

        // Check if we need to show trust dialog
        if response_str.contains("RequestEscalation") || response_str.contains("StartSession") {
            tracing::info!("[usbmuxd] trust dialog required - user must accept on device");
            // Store that we're waiting for trust
            self.pair_records.insert(device_id, b"waiting".to_vec());
            return Ok(());
        }

        // Check if already paired
        if response_str.contains("Success") || response_str.contains("Result") {
            tracing::info!("[usbmuxd] lockdownd handshake successful");
            return Ok(());
        }

        Ok(())
    }

    /// Check if trust dialog is showing for a device
    pub fn is_waiting_for_trust(&self, device_id: u32) -> bool {
        self.pair_records
            .get(&device_id)
            .map(|r| r == b"waiting")
            .unwrap_or(false)
    }

    /// Handle pairing errors with retry logic
    pub async fn handle_pairing_retry(
        &mut self,
        device_id: u32,
        max_retries: u32,
    ) -> Result<(), TransportError> {
        let mut retries = 0;

        while retries < max_retries {
            match self.plist_handshake(device_id).await {
                Ok(()) => {
                    tracing::info!("[usbmuxd] pairing successful after {} retries", retries);
                    return Ok(());
                }
                Err(e) => {
                    retries += 1;
                    tracing::warn!("[usbmuxd] pairing attempt {} failed: {}", retries, e);

                    if retries < max_retries {
                        // Wait before retrying (trust dialog may be showing)
                        tokio::time::sleep(tokio::time::Duration::from_secs(2)).await;
                    }
                }
            }
        }

        Err(TransportError::Connection(format!(
            "pairing failed after {} retries",
            max_retries
        )))
    }

    /// Check if a device is paired
    pub fn is_paired(&self, device_id: u32) -> bool {
        self.pair_records.contains_key(&device_id)
    }

    /// Store a pair record for a device
    pub fn store_pair_record(&mut self, device_id: u32, record: Vec<u8>) {
        self.pair_records.insert(device_id, record);
    }
}

impl Default for UsbmuxdClient {
    fn default() -> Self {
        Self::new()
    }
}

/// iproxy-equivalent port forwarder for iOS devices.
/// Forwards a local TCP port to a device port over USB.
pub struct IproxyForwarder {
    client: UsbmuxdClient,
    device_id: u32,
    device_port: u16,
    local_port: u16,
}

impl IproxyForwarder {
    /// Create a new iproxy forwarder
    pub fn new(client: UsbmuxdClient, device_id: u32, device_port: u16, local_port: u16) -> Self {
        Self {
            client,
            device_id,
            device_port,
            local_port,
        }
    }

    /// Start forwarding traffic
    pub async fn run(&mut self) -> Result<(), TransportError> {
        use tokio::io::copy_bidirectional;
        use tokio::net::TcpListener;

        let listener = TcpListener::bind(format!("127.0.0.1:{}", self.local_port))
            .await
            .map_err(|e| TransportError::Connection(format!("bind local port: {e}")))?;

        tracing::info!(
            "[iproxy] forwarding localhost:{} -> device:{}",
            self.local_port,
            self.device_port
        );

        loop {
            let (mut local_stream, addr) = listener
                .accept()
                .await
                .map_err(|e| TransportError::Connection(format!("accept: {e}")))?;

            tracing::debug!("[iproxy] connection from {}", addr);

            // Reconnect to usbmuxd for each forwarded connection
            self.client.connect().await?;
            let device_stream = self
                .client
                .connect_to_device(self.device_id, self.device_port)
                .await?;
            let mut device_stream = device_stream;

            tokio::spawn(async move {
                if let Err(e) = copy_bidirectional(&mut local_stream, &mut device_stream).await {
                    tracing::warn!("[iproxy] forward error: {e}");
                }
            });
        }
    }
}

#[repr(C, packed)]
struct UsbmuxdHeader {
    version: u32,
    message_type: u32,
    tag: u32,
    body_length: u32,
}

impl UsbmuxdHeader {
    fn to_bytes(&self) -> [u8; USBMUXD_HEADER_SIZE] {
        let mut buf = [0u8; USBMUXD_HEADER_SIZE];
        buf[0..4].copy_from_slice(&self.version.to_le_bytes());
        buf[4..8].copy_from_slice(&self.message_type.to_le_bytes());
        buf[8..12].copy_from_slice(&self.tag.to_le_bytes());
        buf[12..16].copy_from_slice(&self.body_length.to_le_bytes());
        buf
    }

    fn from_bytes(buf: &[u8; USBMUXD_HEADER_SIZE]) -> Self {
        Self {
            version: u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]),
            message_type: u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]),
            tag: u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]),
            body_length: u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]),
        }
    }
}

#[repr(C, packed)]
struct UsbmuxdConnectBody {
    device_id: u32,
    port: u16,
    reserved: u16,
}

impl UsbmuxdConnectBody {
    fn to_bytes(&self) -> [u8; 8] {
        let mut buf = [0u8; 8];
        buf[0..4].copy_from_slice(&self.device_id.to_le_bytes());
        buf[4..6].copy_from_slice(&self.port.to_le_bytes());
        buf[6..8].copy_from_slice(&self.reserved.to_le_bytes());
        buf
    }
}

fn parse_device_add(body: &[u8]) -> Option<UsbmuxDevice> {
    if body.len() < 28 {
        return None;
    }

    let device_id = u32::from_le_bytes([body[0], body[1], body[2], body[3]]);
    let product_id = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
    let usb_device_address = u32::from_le_bytes([body[8], body[9], body[10], body[11]]);
    let padding = u16::from_le_bytes([body[12], body[13]]);
    let location = u32::from_le_bytes([body[14], body[15], body[16], body[17]]);

    // Parse serial number (null-terminated string, starts at offset 18)
    let serial_start = 18;
    let remaining = &body[serial_start..];
    let serial_end = remaining
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(remaining.len());
    let serial = String::from_utf8_lossy(&remaining[..serial_end]).to_string();

    Some(UsbmuxDevice {
        device_id,
        product_id,
        usb_device_address,
        serial,
        padding,
        location,
    })
}
