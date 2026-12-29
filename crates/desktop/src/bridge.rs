// Phase 2g (#69): test-only localhost bridge over the real desktop backend.
//
// The Playwright real-backend specs drive the real frontend through the
// Tauri IPC contract while this process runs the real `ContinuityState`,
// SQLite `Database`, and a loopback QUIC fake device (`QuicServer`). No
// production command path is mocked here: settings hit SQLite, clipboard /
// quick reply / file transfer travel encrypted over loopback QUIC, and device
// events are pushed from the runtime's `LanEvent` channel to the page poller.

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};

use base64::Engine;
use openmirror_core::crypto::keypair::{KeyPair, PublicKey};
use openmirror_core::discovery::pairing::PairingSession;
use openmirror_core::discovery::{LanEndpoint, Platform};
use openmirror_core::protocol::continuity::NotificationMessage;
use openmirror_core::protocol::continuity::{
    FileChunk, FileHashHeader, FileResume, FileTransferHeader, QuickReply,
    FRAME_TYPE_FILE_CHUNK, FRAME_TYPE_FILE_HASH, FRAME_TYPE_FILE_TRANSFER_HEADER,
    FRAME_TYPE_NOTIFICATION_REPLY, STREAM_ID_CLIPBOARD, STREAM_ID_FILE_TRANSFER,
    STREAM_ID_NOTIFICATIONS,
};
use openmirror_core::protocol::control::{parse_clipboard_event, validate_clipboard_text};
use openmirror_core::storage::settings::validate_setting_value;
use openmirror_core::storage::Database;
use openmirror_core::transport::file_transfer::verify_file_digest;
use openmirror_core::transport::quic::{
    connect, IncomingFrame, QuicConfig, QuicServer, QuicTransport,
};
use openmirror_core::transport::Transport;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};

use crate::commands::CapabilitiesPayload;
use crate::commands::{
    validate_clipboard_sync, AppSettingsPayload, ContinuityState, DatabaseState, LanEndpointPayload,
    LanEvent, DESKTOP_LAN_CAPABILITIES, EVENT_CLIPBOARD_REMOTE, EVENT_NOTIFICATION_RECEIVED,
    EVENT_TRANSFER_UPDATE, EVENT_TRANSPORT_HANDOFF,
};

#[derive(Default)]
struct Recorder {
    clipboard: Vec<String>,
    replies: Vec<Value>,
    files: HashMap<u64, (String, Vec<u8>)>,
    completed_files: Vec<Value>,
}

struct BridgeState {
    continuity: Arc<ContinuityState>,
    db: Arc<DatabaseState>,
    events: Arc<StdMutex<Vec<Value>>>,
    recorder: Arc<StdMutex<Recorder>>,
    device_tx: mpsc::Sender<DeviceCommand>,
    // Deterministic stand-in for OS clipboard/notification APIs so automated
    // system flows never touch the host clipboard or notification daemon.
    native_clipboard: StdMutex<String>,
    notification_permission: StdMutex<String>,
    native_notifications: StdMutex<Vec<Value>>,
}

enum DeviceCommand {
    SendClipboard {
        text: String,
        reply: oneshot::Sender<Result<(), String>>,
    },
    SendNotification {
        notification: NotificationMessage,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Disconnect {
        reply: oneshot::Sender<Result<(), String>>,
    },
}

pub async fn run() -> Result<(), String> {
    let pid = std::process::id();
    let transfer_dir = std::env::var("OPENMIRROR_BRIDGE_TRANSFER_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join(format!("openmirror-bridge-{pid}-files")));
    std::fs::create_dir_all(&transfer_dir).map_err(|e| e.to_string())?;

    let db_path = std::env::var("OPENMIRROR_BRIDGE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join(format!("openmirror-bridge-{pid}.db")));
    let _ = std::fs::remove_file(&db_path);
    let db = Database::new(&db_path).map_err(|e| e.to_string())?;
    let db_state = Arc::new(DatabaseState::new());
    *db_state.db.lock().await = Some(db);

    let continuity = Arc::new(ContinuityState::new());
    continuity.set_transfer_dir(transfer_dir);

    // Loopback fake device: real QuicServer + real QuicTransport.
    let device_identity = KeyPair::generate();
    let client_identity = KeyPair::generate();
    let mut device_config = QuicConfig::new(device_identity.clone(), "Fake Phone");
    device_config.expected_peer = Some(client_identity.public().0);
    let server = QuicServer::bind("127.0.0.1:0".parse().unwrap(), device_config)
        .map_err(|e| e.to_string())?;
    let addr = server.local_addr().map_err(|e| e.to_string())?;
    let accept = tokio::spawn(async move { server.accept().await });
    let mut client_config = QuicConfig::new(client_identity, "desktop");
    client_config.expected_peer = Some(device_identity.public().0);
    client_config.capabilities = DESKTOP_LAN_CAPABILITIES;
    let client = connect(addr, client_config)
        .await
        .map_err(|e| e.to_string())?;
    let device = accept
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;

    let local_identity = KeyPair::generate();
    let peer = PublicKey::from_slice(&client.peer_identity()).map_err(|e| e.to_string())?;
    let pairing = PairingSession::begin(
        LanEndpoint {
            fingerprint_hex: "0011223344556677".into(),
            label: "Fake Phone".into(),
            platform: Platform::Android,
            capabilities: DESKTOP_LAN_CAPABILITIES,
            host: "127.0.0.1".into(),
            port: addr.port(),
        },
        local_identity.public(),
        peer,
    )
    .map_err(|e| e.to_string())?;

    let (event_tx, mut event_rx) = mpsc::channel(64);
    continuity
        .install_lan(client, pairing, true, "fake-phone".into(), event_tx)
        .await;

    let events: Arc<StdMutex<Vec<Value>>> = Arc::default();
    if let Some(payload) = continuity.establish_lan("fake-phone") {
        let payload = serde_json::to_value(payload).unwrap_or(Value::Null);
        events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(json!({ "event": EVENT_TRANSPORT_HANDOFF, "payload": payload }));
    }
    let events_sink = events.clone();
    tokio::spawn(async move {
        while let Some(event) = event_rx.recv().await {
            let (name, payload) = match event {
                LanEvent::Handoff(payload) => {
                    (EVENT_TRANSPORT_HANDOFF, serde_json::to_value(payload))
                }
                LanEvent::Clipboard(payload) => {
                    (EVENT_CLIPBOARD_REMOTE, serde_json::to_value(payload))
                }
                LanEvent::Notification(payload) => {
                    (EVENT_NOTIFICATION_RECEIVED, serde_json::to_value(payload))
                }
                LanEvent::Transfer(payload) => {
                    (EVENT_TRANSFER_UPDATE, serde_json::to_value(payload))
                }
            };
            let payload = payload.unwrap_or(Value::Null);
            events_sink
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(json!({ "event": name, "payload": payload }));
        }
    });

    let recorder = Arc::new(StdMutex::new(Recorder::default()));
    let (device_tx, device_rx) = mpsc::channel(16);
    tokio::spawn(run_device(device, device_rx, recorder.clone()));

    let state = Arc::new(BridgeState {
        continuity,
        db: db_state,
        events,
        recorder,
        device_tx,
        native_clipboard: StdMutex::new(String::new()),
        notification_permission: StdMutex::new("default".into()),
        native_notifications: StdMutex::new(Vec::new()),
    });

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    println!("BRIDGE_URL=http://127.0.0.1:{port}");
    let _ = std::io::stdout().flush();

    loop {
        let (stream, _) = listener.accept().await.map_err(|e| e.to_string())?;
        let state = state.clone();
        tokio::spawn(async move {
            let _ = serve_connection(stream, state).await;
        });
    }
}

async fn run_device(
    mut transport: QuicTransport,
    mut cmd_rx: mpsc::Receiver<DeviceCommand>,
    recorder: Arc<StdMutex<Recorder>>,
) {
    loop {
        tokio::select! {
            frame = transport.recv() => {
                match frame {
                    Ok(frame) => {
                        if let Some(resume) = record_frame(&recorder, &frame) {
                            let _ = transport.send_file_resume(&resume).await;
                        }
                    }
                    Err(_) => break,
                }
            }
            command = cmd_rx.recv() => {
                match command {
                    Some(DeviceCommand::SendClipboard { text, reply }) => {
                        let _ = reply.send(transport.send_clipboard(&text).await.map_err(|e| e.to_string()));
                    }
                    Some(DeviceCommand::SendNotification { notification, reply }) => {
                        let _ = reply.send(transport.send_notification(&notification).await.map_err(|e| e.to_string()));
                    }
                    Some(DeviceCommand::Disconnect { reply }) => {
                        transport.disconnect();
                        // Keep the endpoint alive briefly so quinn flushes the
                        // CONNECTION_CLOSE datagram before the fake device drops.
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        let _ = reply.send(Ok(()));
                        break;
                    }
                    None => break,
                }
            }
        }
    }
}

fn record_frame(recorder: &StdMutex<Recorder>, frame: &IncomingFrame) -> Option<FileResume> {
    match (frame.stream_id, frame.frame_type) {
        (STREAM_ID_CLIPBOARD, _) => {
            if let Ok(text) = parse_clipboard_event(&frame.payload) {
                recorder
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clipboard
                    .push(text);
            }
        }
        (STREAM_ID_NOTIFICATIONS, FRAME_TYPE_NOTIFICATION_REPLY) => {
            if let Ok(reply) = QuickReply::decode(&frame.payload) {
                recorder
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .replies
                    .push(json!({ "id": reply.notification_id, "text": reply.text }));
            }
        }
        (STREAM_ID_FILE_TRANSFER, FRAME_TYPE_FILE_TRANSFER_HEADER) => {
            if let Ok(header) = FileTransferHeader::decode(&frame.payload) {
                recorder
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .files
                    .insert(header.transfer_id, (header.file_name, Vec::new()));
                return Some(FileResume {
                    transfer_id: header.transfer_id,
                    next_offset: 0,
                });
            }
        }
        (STREAM_ID_FILE_TRANSFER, FRAME_TYPE_FILE_CHUNK) => {
            if let Ok(chunk) = FileChunk::decode(&frame.payload) {
                if let Some((_, data)) = recorder
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .files
                    .get_mut(&chunk.transfer_id)
                {
                    data.extend_from_slice(&chunk.data);
                }
            }
        }
        (STREAM_ID_FILE_TRANSFER, FRAME_TYPE_FILE_HASH) => {
            if let Ok(hash) = FileHashHeader::decode(&frame.payload) {
                let mut guard = recorder.lock().unwrap_or_else(|e| e.into_inner());
                if let Some((file_name, data)) = guard.files.remove(&hash.transfer_id) {
                    let encoded = base64::engine::general_purpose::STANDARD.encode(&data);
                    let entry = json!({
                        "transferId": hash.transfer_id,
                        "fileName": file_name,
                        "size": data.len(),
                        "dataBase64": encoded,
                    });
                    guard.completed_files.push(entry);
                }
            }
        }
        _ => {}
    }
    None
}

fn recorder_snapshot(recorder: &StdMutex<Recorder>) -> Value {
    let guard = recorder.lock().unwrap_or_else(|e| e.into_inner());
    json!({
        "clipboard": guard.clipboard,
        "replies": guard.replies,
        "files": guard.completed_files,
    })
}

async fn serve_connection(mut stream: TcpStream, state: Arc<BridgeState>) -> std::io::Result<()> {
    let Some((method, path, body)) = read_request(&mut stream).await? else {
        return Ok(());
    };
    if method == "OPTIONS" {
        let headers = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: content-type\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        stream.write_all(headers.as_bytes()).await?;
        return Ok(());
    }
    let response = handle_request(&state, &method, &path, &body).await;
    let payload = serde_json::to_vec(&response).unwrap_or_else(|_| b"{}".to_vec());
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&payload).await?;
    let _ = stream.shutdown().await;
    Ok(())
}

async fn read_request(
    stream: &mut TcpStream,
) -> std::io::Result<Option<(String, String, Vec<u8>)>> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    loop {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&tmp[..n]);
        let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&buf[..pos]).to_string();
        let mut lines = head.split("\r\n");
        let first = lines.next().unwrap_or("");
        let mut parts = first.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let path = parts.next().unwrap_or("").to_string();
        let mut content_length = 0usize;
        for line in lines {
            if let Some((key, value)) = line.split_once(':') {
                if key.eq_ignore_ascii_case("content-length") {
                    content_length = value.trim().parse().unwrap_or(0);
                }
            }
        }
        let start = pos + 4;
        while buf.len() < start + content_length {
            let n = stream.read(&mut tmp).await?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        let end = (start + content_length).min(buf.len());
        return Ok(Some((method, path, buf[start..end].to_vec())));
    }
}

async fn handle_request(state: &BridgeState, method: &str, path: &str, body: &[u8]) -> Value {
    let body_json = || -> Value { serde_json::from_slice(body).unwrap_or(Value::Null) };
    if method == "GET" && path.starts_with("/events") {
        let after = path
            .split_once('?')
            .and_then(|(_, query)| query.split('&').find_map(|kv| kv.strip_prefix("after=")))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        let queue = state.events.lock().unwrap_or_else(|e| e.into_inner());
        let start = after.min(queue.len());
        return json!({ "events": queue[start..], "next": queue.len() });
    }
    if method == "POST" && path == "/device/clipboard" {
        let args = body_json();
        let text = args.get("text").and_then(Value::as_str).unwrap_or("");
        let (tx, rx) = oneshot::channel();
        if state
            .device_tx
            .send(DeviceCommand::SendClipboard {
                text: text.to_string(),
                reply: tx,
            })
            .await
            .is_err()
        {
            return json!({ "ok": false, "error": "device loop closed" });
        }
        return match rx.await {
            Ok(Ok(())) => json!({ "ok": true, "value": null }),
            Ok(Err(error)) => json!({ "ok": false, "error": error }),
            Err(_) => json!({ "ok": false, "error": "device reply dropped" }),
        };
    }
    if method == "POST" && path == "/device/notification" {
        let args = body_json();
        #[derive(serde::Deserialize)]
        struct NotificationArgs {
            id: u64,
            #[serde(rename = "appName")]
            app_name: String,
            title: String,
            body: String,
            timestamp: u64,
            #[serde(rename = "supportsQuickReply", default)]
            supports_quick_reply: bool,
        }
        let Ok(args) = serde_json::from_value::<NotificationArgs>(args) else {
            return json!({ "ok": false, "error": "invalid notification args" });
        };
        let notification = NotificationMessage {
            id: args.id,
            app_name: args.app_name,
            title: args.title,
            body: args.body,
            timestamp_ms: args.timestamp,
            supports_quick_reply: args.supports_quick_reply,
            icon: None,
        };
        let (tx, rx) = oneshot::channel();
        if state
            .device_tx
            .send(DeviceCommand::SendNotification {
                notification,
                reply: tx,
            })
            .await
            .is_err()
        {
            return json!({ "ok": false, "error": "device loop closed" });
        }
        return match rx.await {
            Ok(Ok(())) => json!({ "ok": true, "value": null }),
            Ok(Err(error)) => json!({ "ok": false, "error": error }),
            Err(_) => json!({ "ok": false, "error": "device reply dropped" }),
        };
    }
    if method == "POST" && path == "/device/disconnect" {
        let (tx, rx) = oneshot::channel();
        if state
            .device_tx
            .send(DeviceCommand::Disconnect { reply: tx })
            .await
            .is_err()
        {
            return json!({ "ok": false, "error": "device loop closed" });
        }
        return match rx.await {
            Ok(Ok(())) => json!({ "ok": true, "value": null }),
            Ok(Err(error)) => json!({ "ok": false, "error": error }),
            Err(_) => json!({ "ok": false, "error": "device reply dropped" }),
        };
    }
    if method == "GET" && path == "/device/received" {
        return json!({ "ok": true, "value": recorder_snapshot(&state.recorder) });
    }
    if method == "POST" && path == "/native/clipboard" {
        let args = body_json();
        let text = args.get("text").and_then(Value::as_str).unwrap_or("");
        if validate_clipboard_text(text).is_err() {
            return json!({ "ok": false, "error": "invalid clipboard text" });
        }
        *state.native_clipboard.lock().unwrap_or_else(|e| e.into_inner()) = text.to_string();
        return json!({ "ok": true, "value": null });
    }
    if method == "GET" && path == "/native/state" {
        return json!({
            "ok": true,
            "value": {
                "clipboard": state.native_clipboard.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                "permission": state.notification_permission.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                "notifications": state.native_notifications.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            }
        });
    }
    if method == "POST" && path.starts_with("/invoke/") {
        let cmd = &path["/invoke/".len()..];
        return match invoke_command(state, cmd, body_json()).await {
            Ok(value) => json!({ "ok": true, "value": value }),
            Err(error) => json!({ "ok": false, "error": error }),
        };
    }
    json!({ "ok": false, "error": format!("unknown route {method} {path}") })
}

async fn invoke_command(state: &BridgeState, cmd: &str, args: Value) -> Result<Value, String> {
    let field = |name: &str| -> Result<&str, String> {
        args.get(name)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("missing argument {name}"))
    };
    match cmd {
        "list_devices" => Ok(json!([{ "serial": "BRIDGEUSB1", "state": "device" }])),
        "get_capabilities" => {
            serde_json::to_value(CapabilitiesPayload::current()).map_err(|e| e.to_string())
        }
        "get_app_settings" => {
            let guard = state.db.db.lock().await;
            let db = guard
                .as_ref()
                .ok_or_else(|| "settings database is not initialized".to_string())?;
            let values = db.get_app_settings().map_err(|e| e.to_string())?;
            let payload = AppSettingsPayload {
                theme_preference: values.theme_preference,
                auto_connect_usb: values.auto_connect_usb,
                default_scale_mode: values.default_scale_mode,
                auto_connect_lan: values.auto_connect_lan,
                usb_fallback_to_lan: values.usb_fallback_to_lan,
                clipboard_sync: values.clipboard_sync,
                clipboard_paused: values.clipboard_paused,
                notification_mirroring: values.notification_mirroring,
                drag_drop_transfer: values.drag_drop_transfer,
                audio_forwarding: values.audio_forwarding,
                audio_muted: values.audio_muted,
                audio_volume: values.audio_volume,
                audio_output_device: values.audio_output_device,
                max_bitrate_kbps: values.max_bitrate_kbps,
            };
            serde_json::to_value(payload).map_err(|e| e.to_string())
        }
        "set_app_setting" => {
            let key = field("key")?;
            let value = field("value")?;
            let normalized = validate_setting_value(key, value).map_err(|e| e.to_string())?;
            let guard = state.db.db.lock().await;
            let db = guard
                .as_ref()
                .ok_or_else(|| "settings database is not initialized".to_string())?;
            db.set_setting(key, &normalized)
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "sync_clipboard" => {
            let text = field("text")?;
            let sha256 = field("sha256")?;
            validate_clipboard_sync(text, sha256)?;
            state.continuity.send_clipboard(text.to_string()).await?;
            Ok(Value::Null)
        }
        "send_notification_reply" => {
            let id = args
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| "missing argument id".to_string())?;
            let text = field("text")?;
            state
                .continuity
                .send_notification_reply(id, text.to_string())
                .await?;
            Ok(Value::Null)
        }
        "send_file" => {
            let transfer_id = field("transferId")?;
            let file_name = field("fileName")?;
            let data_base64 = field("dataBase64")?;
            let sha256 = field("sha256")?;
            let data = base64::engine::general_purpose::STANDARD
                .decode(data_base64.as_bytes())
                .map_err(|_| "file data is not valid base64".to_string())?;
            openmirror_core::protocol::continuity::validate_file_name(file_name)
                .map_err(|e| e.to_string())?;
            let digest = verify_file_digest(&data, sha256)?;
            state
                .continuity
                .send_file(transfer_id.to_string(), file_name.to_string(), data, digest)
                .await?;
            Ok(Value::Null)
        }
        "cancel_file_transfer" => {
            let transfer_id = field("transferId")?;
            if transfer_id.is_empty() || transfer_id.len() > 128 {
                return Err("invalid transfer id".into());
            }
            state.continuity.cancel_transfer(transfer_id);
            Ok(Value::Null)
        }
        "read_clipboard_text" => Ok(Value::String(
            state
                .native_clipboard
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        )),
        "write_clipboard_text" => {
            let text = field("text")?;
            validate_clipboard_text(text).map_err(|e| e.to_string())?;
            *state.native_clipboard.lock().unwrap_or_else(|e| e.into_inner()) = text.to_string();
            Ok(Value::Null)
        }
        "notification_permission" => Ok(Value::String(
            state
                .notification_permission
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        )),
        "request_notification_permission" => {
            *state
                .notification_permission
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = "granted".into();
            Ok(Value::String("granted".into()))
        }
        "show_native_notification" => {
            let app_name = field("appName")?;
            let title = field("title")?;
            let body = field("body")?;
            if state
                .notification_permission
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_str()
                != "granted"
            {
                return Err("desktop notification permission is not granted".into());
            }
            state
                .native_notifications
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(json!({ "title": format!("{app_name}: {title}"), "body": body }));
            Ok(Value::Null)
        }
        "list_saved_lan_endpoints" => {
            let guard = state.db.db.lock().await;
            let db = guard
                .as_ref()
                .ok_or_else(|| "settings database is not initialized".to_string())?;
            let endpoints = db.list_lan_endpoints().map_err(|e| e.to_string())?;
            let payload: Vec<LanEndpointPayload> = endpoints.into_iter().map(Into::into).collect();
            serde_json::to_value(payload).map_err(|e| e.to_string())
        }
        "save_lan_endpoint" => {
            let endpoint: LanEndpointPayload = args
                .get("endpoint")
                .cloned()
                .ok_or_else(|| "missing argument endpoint".to_string())
                .and_then(|value| {
                    serde_json::from_value(value).map_err(|e| format!("invalid endpoint: {e}"))
                })?;
            let endpoint = LanEndpoint::try_from(endpoint)?;
            let guard = state.db.db.lock().await;
            let db = guard
                .as_ref()
                .ok_or_else(|| "settings database is not initialized".to_string())?;
            db.save_lan_endpoint(&endpoint).map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "delete_saved_lan_endpoint" => {
            let fingerprint = field("fingerprint")?;
            let guard = state.db.db.lock().await;
            let db = guard
                .as_ref()
                .ok_or_else(|| "settings database is not initialized".to_string())?;
            let removed = db
                .delete_lan_endpoint(fingerprint)
                .map_err(|e| e.to_string())?;
            Ok(Value::Bool(removed))
        }
        "discover_lan_devices" => Ok(json!([])),
        "pair_lan_device" => Err("LAN pairing is not available in the test bridge".into()),
        "forward_port" | "establish_forward" | "start_raw_session" | "stop_session"
        | "send_touch" | "send_key" | "send_keycode" | "send_scroll" | "send_rotate"
        | "take_screenshot" | "verify_fingerprint" | "reject_fingerprint" => Ok(Value::Null),
        _ => Err(format!("unsupported bridge command: {cmd}")),
    }
}
