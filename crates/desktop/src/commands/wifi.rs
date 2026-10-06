// WiFi discovery and connection commands.

use std::sync::Arc;

use serde::Serialize;
use specta::Type;
use tauri::Emitter;
use tauri::State;

use crate::render::Renderer;

use super::{write_frame_to_recorder, RecordingState, SessionState, WifiDiscoveryState, ACTIVE_SERIALS, ControlSender};

/// WiFi device info returned to frontend.
#[derive(Serialize, Type, Clone)]
pub struct WifiDevice {
    pub name: String,
    pub hostname: String,
    pub port: u16,
    pub addresses: Vec<String>,
    pub nickname: Option<String>,
}

/// Start mDNS discovery for WiFi devices.
/// Emits "wifi:device-found" and "wifi:device-lost" events.
/// Populates `WifiDiscoveryState.device_cache` with serial → addr mapping.
#[tauri::command]
#[specta::specta]
pub async fn start_wifi_discovery(
    app: tauri::AppHandle,
    state: State<'_, WifiDiscoveryState>,
) -> Result<(), String> {
    // Stop any existing discovery first
    if let Some(existing) = state.daemon.lock().await.take() {
        let _ = existing.stop();
    }

    let daemon =
        openmirror_core::discovery::mdns::DiscoveryDaemon::new().map_err(|e| e.to_string())?;

    let mut events = daemon.events();

    // Store the daemon handle for later cleanup
    *state.daemon.lock().await = Some(daemon);

    // Clone cache Arc for the event loop
    let cache = state.device_cache.clone();

    tauri::async_runtime::spawn(async move {
        while let Some(event) = events.recv().await {
            match event {
                openmirror_core::discovery::mdns::DiscoveryEvent::DeviceFound(device) => {
                    // Populate address cache: use first address as "host:port"
                    if let Some(addr) = device.addresses.first() {
                        let key = device.name.clone();
                        let value = format!("{}:{}", addr, device.port);
                        cache.lock().await.insert(key, value);
                    }

                    let wifi_device = WifiDevice {
                        name: device.name,
                        hostname: device.hostname,
                        port: device.port,
                        addresses: device.addresses,
                        nickname: device.properties.get("nick").cloned(),
                    };
                    let _ = app.emit("wifi:device-found", &wifi_device);
                }
                openmirror_core::discovery::mdns::DiscoveryEvent::DeviceLost(name) => {
                    cache.lock().await.remove(&name);
                    let _ = app.emit("wifi:device-lost", &name);
                }
            }
        }
    });

    tracing::info!("[wifi] discovery started");
    Ok(())
}

/// Stop mDNS discovery and clear device cache.
#[tauri::command]
#[specta::specta]
pub async fn stop_wifi_discovery(state: State<'_, WifiDiscoveryState>) -> Result<(), String> {
    if let Some(daemon) = state.daemon.lock().await.take() {
        daemon.stop().map_err(|e| e.to_string())?;
    }
    state.device_cache.lock().await.clear();
    tracing::info!("[wifi] discovery stopped");
    Ok(())
}

/// Connect to a WiFi device via QUIC.
/// Accepts a serial (mDNS name), resolves address from discovery cache.
#[tauri::command]
#[specta::specta]
pub async fn connect_wifi(
    serial: String,
    state: State<'_, SessionState>,
    wifi_state: State<'_, WifiDiscoveryState>,
    renderer: State<'_, Arc<Renderer>>,
    recording_state: State<'_, Arc<RecordingState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    use openmirror_core::transport::Transport;
    use std::time::Duration;
    use tokio::time::timeout;

    if !ACTIVE_SERIALS.lock().unwrap_or_else(|e| e.into_inner()).insert(serial.clone()) {
        return Err("session already active".into());
    }

    macro_rules! release_guard {
        () => {
            ACTIVE_SERIALS.lock().unwrap_or_else(|e| e.into_inner()).remove(&serial);
        };
    }

    // Look up address from cache
    let addr = wifi_state
        .device_cache
        .lock()
        .await
        .get(&serial)
        .cloned()
        .ok_or_else(|| {
            release_guard!();
            format!("device '{serial}' not found in discovery cache — is WiFi discovery running?")
        })?;

    // Connect with exponential backoff (1s, 2s, 4s, capped at 4s)
    tracing::info!("[wifi] connecting to {serial} at {addr}");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut attempt = 0;
    let transport;
    loop {
        attempt += 1;
        match openmirror_core::transport::quic::QuicTransport::connect(&addr).await {
            Ok(t) => {
                transport = t;
                break;
            }
            Err(e) => {
                if tokio::time::Instant::now() >= deadline {
                    release_guard!();
                    return Err(format!("QUIC connect failed after {attempt} attempts: {e}"));
                }
                let backoff = std::cmp::min(1u64 << ((attempt - 1).min(2) as u32), 4);
                tracing::warn!(
                    "[wifi] attempt {attempt}: QUIC connect failed: {e}, retrying in {backoff}s"
                );
                tokio::time::sleep(Duration::from_secs(backoff)).await;
            }
        }
    }

    tracing::info!("[wifi] connected, waiting for first frame");

    // Use the SAS from the E2E handshake (not the TLS fingerprint)
    let sas = transport.sas().to_string();
    let peer_key = transport.peer_pubkey();
    let _ = app.emit("session:fingerprint", &sas);

    // Check if peer is already trusted (TOFU: Trust On First Use)
    let auto_trusted = if let Some(pk) = peer_key {
        if let Ok(trusted) = openmirror_core::crypto::trusted_peers::TrustedPeers::load() {
            trusted.is_trusted(&serial, &pk)
        } else {
            false
        }
    } else {
        false
    };

    if auto_trusted {
        tracing::info!("[wifi] peer {serial} is trusted, auto-verifying SAS");
        *state.sas_verified.lock().await = true;
        let _ = app.emit("session:auto-trusted", &serial);
    }

    // Store serial and peer pubkey for trusted peer persistence on verify
    *state.current_serial.lock().await = Some(serial.clone());
    *state.peer_pubkey.lock().await = peer_key;

    // Wrap transport in Arc<Mutex> for shared access (control sender + reader task)
    let transport = std::sync::Arc::new(tokio::sync::Mutex::new(transport));

    // Store encrypted control sender for input handlers
    *state.control_sender.lock().await = Some(ControlSender::Wifi(transport.clone()));

    // Read first frame
    let first_frame = {
        let mut guard = transport.lock().await;
        timeout(Duration::from_secs(5), guard.read_video_frame()).await
    };
    match first_frame {
        Ok(Ok((_seq, _ts, width, height, _is_keyframe, data))) => {
            tracing::info!("[wifi] first frame: {width}x{height}");
            let r = renderer.inner().clone();
            r.feed_nal(&data, width, height, 0).map_err(|e| {
                release_guard!();
                format!("feed_nal: {e}")
            })?;

            // Cache resolution from first frame
            state.set_resolution(width, height).await;
            let _ = app.emit(
                "session:resolution",
                serde_json::json!({ "width": width, "height": height }),
            );

            // Spawn frame reader task with adaptive bitrate feedback
            let recording_state_clone: Arc<RecordingState> = recording_state.inner().clone();
            let app_handle = app.clone();
            let serial_clone = serial.clone();
            let transport_clone = transport.clone();
            tauri::async_runtime::spawn(async move {
                use openmirror_core::transport::Transport;
                use openmirror_core::transport::BitrateHint;
                use std::time::Instant;

                // ponytail: adaptive bitrate — simple latency-based feedback
                let mut current_bitrate_bps: u32 = 8_000_000; // 8 Mbps initial
                let min_bitrate_bps: u32 = 1_000_000;   // 1 Mbps floor
                let max_bitrate_bps: u32 = 20_000_000;  // 20 Mbps ceiling
                let mut last_bitrate_update = Instant::now();
                let mut frame_times: Vec<u128> = Vec::with_capacity(60);

                loop {
                    let decode_start = Instant::now();
                    match transport_clone.lock().await.read_video_frame().await {
                        Ok((_seq, _ts, width, height, _is_keyframe, data)) => {
                            let decode_ms = decode_start.elapsed().as_millis();
                            frame_times.push(decode_ms);
                            if frame_times.len() > 120 {
                                frame_times.remove(0);
                            }

                            if let Err(e) = r.feed_nal(&data, width, height, _ts) {
                                tracing::error!("[wifi] feed_nal error: {e}");
                            }
                            write_frame_to_recorder(&data, &recording_state_clone).await;

                            // Adaptive bitrate: adjust every 500ms
                            if last_bitrate_update.elapsed().as_millis() >= 500 && frame_times.len() >= 10 {
                                let p50_idx = frame_times.len() / 2;
                                let mut sorted = frame_times.clone();
                                sorted.sort();
                                let p50_ms = sorted[p50_idx];

                                // Simple PID-ish: increase if latency < 30ms, decrease if > 50ms
                                let new_bitrate = if p50_ms < 30 {
                                    current_bitrate_bps.saturating_add(2_000_000).min(max_bitrate_bps)
                                } else if p50_ms > 50 {
                                    current_bitrate_bps.saturating_sub(3_000_000).max(min_bitrate_bps)
                                } else {
                                    current_bitrate_bps
                                };

                                if new_bitrate != current_bitrate_bps {
                                    tracing::info!(
                                        "[wifi] adaptive bitrate: {p50_ms}ms p50 → {}kbps (was {}kbps)",
                                        new_bitrate / 1000,
                                        current_bitrate_bps / 1000
                                    );
                                    current_bitrate_bps = new_bitrate;
                                }

                                if let Err(e) = transport_clone.lock().await.send_bitrate_hint(BitrateHint {
                                    max_bitrate_bps: current_bitrate_bps,
                                }).await {
                                    tracing::warn!("[wifi] send bitrate hint failed: {e}");
                                }
                                last_bitrate_update = Instant::now();
                            }
                        }
                        Err(e) => {
                            tracing::error!("[wifi] read error: {e}");
                            let _ = app_handle.emit("wifi:disconnected", &e.to_string());
                            break;
                        }
                    }
                }
                ACTIVE_SERIALS.lock().unwrap_or_else(|e| e.into_inner()).remove(&serial_clone);
            });

            Ok(())
        }
        Ok(Err(e)) => {
            release_guard!();
            Err(format!("first frame error: {e}"))
        }
        Err(_) => {
            release_guard!();
            Err("timeout waiting for first frame".into())
        }
    }
}
