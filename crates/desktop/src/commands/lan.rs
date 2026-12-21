// Phase 2c (#65): mDNS discovery and saved LAN endpoint persistence.
// Discovery returns validated endpoints; pairing/trust stays in core with the
// OS keychain, and SQLite stores discovery metadata only. Wiring a live QUIC
// handshake to `PairingSession` belongs to the desktop LAN peer (#64/#66).

use std::sync::Arc;
use std::time::Duration;

use openmirror_core::discovery::browser::discover_lan_devices as browse_lan_devices;
use openmirror_core::discovery::{LanEndpoint, Platform};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;

use super::DatabaseState;

const DEFAULT_DISCOVERY_TIMEOUT_MS: u32 = 3_000;
const MIN_DISCOVERY_TIMEOUT_MS: u32 = 500;
const MAX_DISCOVERY_TIMEOUT_MS: u32 = 10_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct LanEndpointPayload {
    pub fingerprint: String,
    pub label: String,
    pub platform: String,
    pub capabilities: u32,
    pub host: String,
    pub port: u16,
}

impl From<LanEndpoint> for LanEndpointPayload {
    fn from(endpoint: LanEndpoint) -> Self {
        Self {
            fingerprint: endpoint.fingerprint_hex,
            label: endpoint.label,
            platform: endpoint.platform.as_str().to_string(),
            capabilities: endpoint.capabilities,
            host: endpoint.host,
            port: endpoint.port,
        }
    }
}

impl TryFrom<LanEndpointPayload> for LanEndpoint {
    type Error = String;

    fn try_from(payload: LanEndpointPayload) -> Result<Self, Self::Error> {
        let platform = Platform::parse(&payload.platform)
            .ok_or_else(|| format!("unsupported platform: {}", payload.platform))?;
        let endpoint = LanEndpoint {
            fingerprint_hex: payload.fingerprint,
            label: payload.label,
            platform,
            capabilities: payload.capabilities,
            host: payload.host,
            port: payload.port,
        };
        endpoint.validate().map_err(|e| e.to_string())?;
        Ok(endpoint)
    }
}

/// Browse `_openmirror._tcp.local.` for a bounded window and return validated
/// LAN endpoints. Timeout is clamped to 500..=10000 ms (default 3000).
#[tauri::command]
#[specta::specta]
pub async fn discover_lan_devices(
    timeout_ms: Option<u32>,
) -> Result<Vec<LanEndpointPayload>, String> {
    let timeout = Duration::from_millis(u64::from(
        timeout_ms
            .unwrap_or(DEFAULT_DISCOVERY_TIMEOUT_MS)
            .clamp(MIN_DISCOVERY_TIMEOUT_MS, MAX_DISCOVERY_TIMEOUT_MS),
    ));
    let endpoints = tokio::task::spawn_blocking(move || browse_lan_devices(timeout))
        .await
        .map_err(|e| format!("discovery task failed: {e}"))?
        .map_err(|e| e.to_string())?;
    Ok(endpoints.into_iter().map(Into::into).collect())
}

/// Saved LAN endpoints from SQLite (metadata only; keys live in the OS keychain).
#[tauri::command]
#[specta::specta]
pub async fn list_saved_lan_endpoints(
    db_state: State<'_, Arc<DatabaseState>>,
) -> Result<Vec<LanEndpointPayload>, String> {
    let guard = db_state.db.lock().await;
    let db = guard
        .as_ref()
        .ok_or_else(|| "settings database is not initialized".to_string())?;
    let endpoints = db.list_lan_endpoints().map_err(|e| e.to_string())?;
    Ok(endpoints.into_iter().map(Into::into).collect())
}

/// Validate and persist a discovered LAN endpoint.
#[tauri::command]
#[specta::specta]
pub async fn save_lan_endpoint(
    endpoint: LanEndpointPayload,
    db_state: State<'_, Arc<DatabaseState>>,
) -> Result<(), String> {
    let endpoint = LanEndpoint::try_from(endpoint)?;
    let guard = db_state.db.lock().await;
    let db = guard
        .as_ref()
        .ok_or_else(|| "settings database is not initialized".to_string())?;
    db.save_lan_endpoint(&endpoint).map_err(|e| e.to_string())
}

/// Remove a saved LAN endpoint. Returns whether a row existed.
#[tauri::command]
#[specta::specta]
pub async fn delete_saved_lan_endpoint(
    fingerprint: String,
    db_state: State<'_, Arc<DatabaseState>>,
) -> Result<bool, String> {
    let guard = db_state.db.lock().await;
    let db = guard
        .as_ref()
        .ok_or_else(|| "settings database is not initialized".to_string())?;
    db.delete_lan_endpoint(&fingerprint)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmirror_core::discovery::LAN_DEFAULT_PORT;

    fn payload() -> LanEndpointPayload {
        LanEndpointPayload {
            fingerprint: "0011223344556677".into(),
            label: "Pixel 8".into(),
            platform: "android".into(),
            capabilities: 1 << 0,
            host: "127.0.0.1".into(),
            port: LAN_DEFAULT_PORT,
        }
    }

    #[test]
    fn endpoint_payload_round_trips_and_validates() {
        let endpoint = LanEndpoint::try_from(payload()).expect("valid payload");
        assert_eq!(LanEndpointPayload::from(endpoint), payload());
    }

    #[test]
    fn endpoint_payload_rejects_invalid_values() {
        let mut bad = payload();
        bad.platform = "windows".into();
        assert!(LanEndpoint::try_from(bad).is_err());

        let mut bad = payload();
        bad.fingerprint = "not-hex".into();
        assert!(LanEndpoint::try_from(bad).is_err());

        let mut bad = payload();
        bad.host = "127.0.0.1\n".into();
        assert!(LanEndpoint::try_from(bad).is_err());

        let mut bad = payload();
        bad.port = 0;
        assert!(LanEndpoint::try_from(bad).is_err());

        let mut bad = payload();
        bad.capabilities = 1 << 31;
        assert!(LanEndpoint::try_from(bad).is_err());
    }
}
