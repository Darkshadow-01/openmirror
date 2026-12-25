// Persistent paired-device registry + local session history (#91).
// SQLite stores metadata only; trust pins live in the OS keychain and are
// removed by `forget_paired_device` so the next connection must re-verify SAS.

use std::sync::Arc;

use openmirror_core::discovery::pairing::{KeychainPeerPins, PeerPinStore};
use openmirror_core::protocol::continuity::{
    CAPABILITY_AUDIO, CAPABILITY_CLIPBOARD, CAPABILITY_CONTROL, CAPABILITY_FILE_TRANSFER,
    CAPABILITY_NOTIFICATIONS, CAPABILITY_VIDEO,
};
use openmirror_core::storage::paired_devices::{
    PairedDevice, SessionHistoryEntry, DEFAULT_DEVICE_PERMISSIONS,
};
use openmirror_core::storage::Database;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;

use super::continuity::{video_settings_from_prefs, ContinuityState};
use super::{DatabaseState, SessionState};

const DEFAULT_HISTORY_LIMIT: u32 = 50;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PairedDevicePermissionsPayload {
    pub clipboard: bool,
    pub notifications: bool,
    pub file_transfer: bool,
    pub control: bool,
    pub audio: bool,
    pub screen: bool,
}

impl PairedDevicePermissionsPayload {
    pub fn to_mask(&self) -> u32 {
        let mut mask = 0;
        if self.clipboard {
            mask |= CAPABILITY_CLIPBOARD;
        }
        if self.notifications {
            mask |= CAPABILITY_NOTIFICATIONS;
        }
        if self.file_transfer {
            mask |= CAPABILITY_FILE_TRANSFER;
        }
        if self.control {
            mask |= CAPABILITY_CONTROL;
        }
        if self.audio {
            mask |= CAPABILITY_AUDIO;
        }
        if self.screen {
            mask |= CAPABILITY_VIDEO;
        }
        mask
    }
}

impl From<u32> for PairedDevicePermissionsPayload {
    fn from(mask: u32) -> Self {
        Self {
            clipboard: mask & CAPABILITY_CLIPBOARD != 0,
            notifications: mask & CAPABILITY_NOTIFICATIONS != 0,
            file_transfer: mask & CAPABILITY_FILE_TRANSFER != 0,
            control: mask & CAPABILITY_CONTROL != 0,
            audio: mask & CAPABILITY_AUDIO != 0,
            screen: mask & CAPABILITY_VIDEO != 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PairedDevicePayload {
    pub fingerprint: String,
    pub nickname: String,
    pub platform: String,
    pub last_seen_at: i64,
    pub preferred_codec: String,
    pub preferred_max_size: u32,
    pub preferred_max_fps: u16,
    pub preferred_bitrate_kbps: u32,
    pub permissions: PairedDevicePermissionsPayload,
}

impl From<PairedDevice> for PairedDevicePayload {
    fn from(device: PairedDevice) -> Self {
        Self {
            fingerprint: device.fingerprint_hex,
            nickname: device.nickname,
            platform: device.platform,
            last_seen_at: device.last_seen_at,
            preferred_codec: device.preferred_codec,
            preferred_max_size: device.preferred_max_size,
            preferred_max_fps: device.preferred_max_fps,
            preferred_bitrate_kbps: device.preferred_bitrate_kbps,
            permissions: PairedDevicePermissionsPayload::from(device.permissions_mask),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SessionHistoryPayload {
    pub id: i64,
    pub device_id: String,
    pub transport: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub disconnect_reason: Option<String>,
}

impl From<SessionHistoryEntry> for SessionHistoryPayload {
    fn from(entry: SessionHistoryEntry) -> Self {
        Self {
            id: entry.id,
            device_id: entry.device_id,
            transport: entry.transport,
            started_at: entry.started_at,
            ended_at: entry.ended_at,
            disconnect_reason: entry.disconnect_reason,
        }
    }
}

/// Remove the OS-keychain trust pin first, then the registry row. If the pin
/// cannot be removed the row is kept so the UI never claims a device is
/// untrusted while its pin still exists.
pub fn revoke_paired_device(
    db: &Database,
    pins: &dyn PeerPinStore,
    fingerprint_hex: &str,
) -> Result<bool, String> {
    pins.unpin(fingerprint_hex)
        .map_err(|e| format!("failed to remove trust pin: {e}"))?;
    db.delete_paired_device(fingerprint_hex)
        .map_err(|e| e.to_string())
}

async fn with_db<T>(
    db_state: &DatabaseState,
    f: impl FnOnce(&Database) -> Result<T, String>,
) -> Result<T, String> {
    let guard = db_state.db.lock().await;
    let db = guard
        .as_ref()
        .ok_or_else(|| "settings database is not initialized".to_string())?;
    f(db)
}

#[tauri::command]
#[specta::specta]
pub async fn list_paired_devices(
    db_state: State<'_, Arc<DatabaseState>>,
) -> Result<Vec<PairedDevicePayload>, String> {
    with_db(&db_state, |db| {
        db.list_paired_devices()
            .map(|list| list.into_iter().map(Into::into).collect())
            .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn rename_paired_device(
    fingerprint: String,
    nickname: String,
    db_state: State<'_, Arc<DatabaseState>>,
) -> Result<PairedDevicePayload, String> {
    with_db(&db_state, |db| {
        db.rename_paired_device(&fingerprint, &nickname)
            .map(Into::into)
            .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn set_paired_device_prefs(
    fingerprint: String,
    codec: String,
    max_size: u32,
    max_fps: u16,
    bitrate_kbps: u32,
    continuity: State<'_, Arc<ContinuityState>>,
    session: State<'_, SessionState>,
    db_state: State<'_, Arc<DatabaseState>>,
) -> Result<PairedDevicePayload, String> {
    let settings = video_settings_from_prefs(&codec, max_size, max_fps, bitrate_kbps)?;
    // Fail closed against known device support before persisting anything.
    if let Some(caps) = continuity.inner().video_capabilities_for(&fingerprint) {
        caps.supports_settings(&settings)
            .map_err(|e| e.to_string())?;
    }
    let device = with_db(&db_state, |db| {
        db.set_paired_device_prefs(&fingerprint, &codec, max_size, max_fps, bitrate_kbps)
            .map(Into::into)
            .map_err(|e| e.to_string())
    })
    .await?;

    // Live apply over the active leg when it belongs to this device.
    if let Err(error) = continuity
        .inner()
        .send_lan_video_settings(&fingerprint, settings.clone())
        .await
    {
        tracing::warn!(%error, "[video] live LAN video settings failed");
    }
    if continuity.inner().usb_video_fingerprint().as_deref() == Some(fingerprint.as_str()) {
        if let Some(sender) = session.control_sender.lock().await.as_ref() {
            if let Err(error) = sender.send_video_settings(&settings).await {
                tracing::warn!(%error, "[video] live USB video settings failed");
            }
        }
    }
    Ok(device)
}

#[tauri::command]
#[specta::specta]
pub async fn set_paired_device_permissions(
    fingerprint: String,
    permissions: PairedDevicePermissionsPayload,
    db_state: State<'_, Arc<DatabaseState>>,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<PairedDevicePayload, String> {
    let mask = permissions.to_mask();
    let updated = with_db(&db_state, |db| {
        db.set_paired_device_permissions(&fingerprint, mask)
            .map(Into::into)
            .map_err(|e| e.to_string())
    })
    .await?;
    continuity
        .inner()
        .apply_device_permissions(&fingerprint, mask);
    Ok(updated)
}

/// Forget a paired device and revoke its OS-keychain trust pin.
#[tauri::command]
#[specta::specta]
pub async fn forget_paired_device(
    fingerprint: String,
    db_state: State<'_, Arc<DatabaseState>>,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<bool, String> {
    let db = {
        let guard = db_state.db.lock().await;
        guard
            .as_ref()
            .cloned()
            .ok_or_else(|| "settings database is not initialized".to_string())?
    };
    let fp = fingerprint.clone();
    let deleted = tokio::task::spawn_blocking(move || {
        revoke_paired_device(&db, &KeychainPeerPins::new(), &fp)
    })
    .await
    .map_err(|e| format!("revoke task failed: {e}"))??;
    if deleted {
        continuity
            .inner()
            .apply_device_permissions(&fingerprint, DEFAULT_DEVICE_PERMISSIONS);
    }
    Ok(deleted)
}

#[tauri::command]
#[specta::specta]
pub async fn list_session_history(
    limit: Option<u32>,
    db_state: State<'_, Arc<DatabaseState>>,
) -> Result<Vec<SessionHistoryPayload>, String> {
    let limit = limit.unwrap_or(DEFAULT_HISTORY_LIMIT) as usize;
    with_db(&db_state, |db| {
        db.list_session_history(limit)
            .map(|list| list.into_iter().map(Into::into).collect())
            .map_err(|e| e.to_string())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmirror_core::crypto::keypair::{KeyPair, PublicKey};
    use openmirror_core::discovery::pairing::PairingSession;
    use openmirror_core::discovery::{LanEndpoint, Platform};
    use std::collections::HashMap;
    use std::sync::Mutex;

    const FP: &str = "0011223344556677";

    #[derive(Default)]
    struct FakePins {
        pins: Mutex<HashMap<String, PublicKey>>,
        fail_unpin: bool,
    }

    impl PeerPinStore for FakePins {
        fn pinned_key(
            &self,
            fingerprint_hex: &str,
        ) -> Result<Option<PublicKey>, openmirror_core::error::DiscoveryError> {
            Ok(self.pins.lock().unwrap().get(fingerprint_hex).copied())
        }

        fn pin_key(
            &self,
            fingerprint_hex: &str,
            key: &PublicKey,
        ) -> Result<(), openmirror_core::error::DiscoveryError> {
            self.pins
                .lock()
                .unwrap()
                .insert(fingerprint_hex.to_string(), *key);
            Ok(())
        }

        fn unpin(
            &self,
            fingerprint_hex: &str,
        ) -> Result<(), openmirror_core::error::DiscoveryError> {
            if self.fail_unpin {
                return Err(openmirror_core::error::DiscoveryError::Keychain(
                    "mock unpin failure".into(),
                ));
            }
            self.pins.lock().unwrap().remove(fingerprint_hex);
            Ok(())
        }
    }

    fn endpoint() -> LanEndpoint {
        LanEndpoint {
            fingerprint_hex: FP.into(),
            label: "Pixel 8".into(),
            platform: Platform::Android,
            capabilities: 0,
            host: "127.0.0.1".into(),
            port: 7200,
        }
    }

    #[test]
    fn revoke_removes_pin_and_forces_sas_next_time() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("devices.db")).unwrap();
        let pins = FakePins::default();
        let local = KeyPair::generate();
        let peer = KeyPair::generate().public();

        let pairing = PairingSession::begin(endpoint(), local.public(), peer).unwrap();
        assert!(pairing.confirm(&pins, true).is_ok());
        db.upsert_paired_device(FP, "Pixel 8", "android").unwrap();
        db.record_session_start(FP, "lan").unwrap();
        db.close_open_session(FP, "user_stop").unwrap();
        assert!(PairingSession::is_known_peer(&endpoint(), &peer, &pins).unwrap());

        assert!(revoke_paired_device(&db, &pins, FP).unwrap());
        assert!(!PairingSession::is_known_peer(&endpoint(), &peer, &pins).unwrap());
        assert!(db.get_paired_device(FP).unwrap().is_none());
        // Local session history is retained after forgetting.
        assert_eq!(db.list_session_history(10).unwrap().len(), 1);
    }

    #[test]
    fn revoke_keeps_registry_row_when_pin_removal_fails() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("devices.db")).unwrap();
        db.upsert_paired_device(FP, "Pixel 8", "android").unwrap();
        let pins = FakePins {
            fail_unpin: true,
            ..Default::default()
        };

        assert!(revoke_paired_device(&db, &pins, FP).is_err());
        assert!(db.get_paired_device(FP).unwrap().is_some());
    }

    #[test]
    fn payloads_map_registry_and_history_fields() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("devices.db")).unwrap();
        let device = db.upsert_paired_device(FP, "Phone", "android").unwrap();
        let payload: PairedDevicePayload = device.into();
        assert_eq!(payload.fingerprint, FP);
        assert_eq!(payload.nickname, "Phone");
        assert_eq!(payload.platform, "android");
        assert!(payload.last_seen_at > 0);
        assert!(payload.permissions.screen);
        assert!(payload.permissions.control);
        assert!(!payload.permissions.clipboard);
        assert!(!payload.permissions.notifications);
        assert!(!payload.permissions.file_transfer);
        assert!(!payload.permissions.audio);
        let all = PairedDevicePermissionsPayload {
            clipboard: true,
            notifications: true,
            file_transfer: true,
            control: true,
            audio: true,
            screen: true,
        };
        assert_eq!(
            PairedDevicePermissionsPayload::from(all.to_mask()),
            all
        );

        db.record_session_start(FP, "lan").unwrap();
        let entry = db.list_session_history(1).unwrap().remove(0);
        let history: SessionHistoryPayload = entry.into();
        assert_eq!(history.device_id, FP);
        assert_eq!(history.transport, "lan");
        assert!(history.ended_at.is_none());
    }
}
