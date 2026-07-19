// Command modules: re-exports and shared state types.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use tokio::sync::Mutex;

use crate::db::Database;
use crate::recording::Recorder;

pub mod device;
pub mod input;
pub mod recording;
pub mod session;
pub mod wifi;

// Re-export all commands for Tauri registration
pub use device::*;
pub use input::*;
pub use recording::{start_recording, stop_recording, write_frame_to_recorder};
pub use session::*;
pub use wifi::*;

use std::sync::LazyLock;
pub static ACTIVE_SERIALS: LazyLock<std::sync::Mutex<HashSet<String>>> =
    LazyLock::new(|| std::sync::Mutex::new(HashSet::new()));

pub struct RecordingState {
    pub recorder: Mutex<Option<Recorder>>,
}

pub struct DatabaseState {
    pub db: Mutex<Option<Database>>,
}

pub struct WifiDiscoveryState {
    pub daemon: Mutex<Option<openmirror_core::discovery::mdns::DiscoveryDaemon>>,
    /// Cache of discovered WiFi devices: serial (mDNS name) → "host:port"
    pub device_cache: Arc<Mutex<HashMap<String, String>>>,
}

pub struct SessionState {
    /// Track touch-down positions per pointer for tap vs swipe detection.
    pub touch_starts: Mutex<HashMap<(String, i32), (f32, f32)>>,
    /// Cached device resolution (width, height) from `adb shell wm size`.
    pub resolution: Mutex<Option<(u32, u32)>>,
    /// Active session ID for lifecycle tracking.
    pub current_session_id: Mutex<Option<i64>>,
    /// Active reader task handle for cleanup on session stop.
    pub reader_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl SessionState {
    pub fn new() -> Self {
        Self {
            touch_starts: Mutex::new(HashMap::new()),
            resolution: Mutex::new(None),
            current_session_id: Mutex::new(None),
            reader_task: Mutex::new(None),
        }
    }

    pub async fn set_resolution(&self, w: u32, h: u32) {
        *self.resolution.lock().await = Some((w, h));
    }

    pub async fn get_resolution(&self) -> Option<(u32, u32)> {
        *self.resolution.lock().await
    }
}

impl RecordingState {
    pub fn new() -> Self {
        Self {
            recorder: Mutex::new(None),
        }
    }
}

impl DatabaseState {
    pub fn new() -> Self {
        Self {
            db: Mutex::new(None),
        }
    }

    pub async fn init(&self) -> Result<(), String> {
        let db = Database::new().await?;
        let mut db_lock = self.db.lock().await;
        *db_lock = Some(db);
        Ok(())
    }
}

impl WifiDiscoveryState {
    pub fn new() -> Self {
        Self {
            daemon: Mutex::new(None),
            device_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

/// Resolve the Android server APK path.
/// Priority: OPENMIRROR_APK_PATH env var → bundled path relative to manifest.
pub fn resolve_apk_path() -> Result<std::path::PathBuf, String> {
    if let Ok(path) = std::env::var("OPENMIRROR_APK_PATH") {
        let p = std::path::PathBuf::from(&path);
        if p.exists() {
            return Ok(p);
        }
        return Err(format!(
            "OPENMIRROR_APK_PATH set to '{path}' but file not found"
        ));
    }
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let apk = manifest_dir
        .join("../../android-server/server-apk/build/outputs/apk/debug/server-apk-debug.apk");
    if apk.exists() {
        return Ok(apk);
    }
    Err(format!(
        "APK not found at {}. Build: cd android-server && bash build-apk.sh, \
         or set OPENMIRROR_APK_PATH env var",
        apk.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_backoff_calculation() {
        // Verify backoff progression: 1s, 2s, 4s, 4s, 4s (capped at 4s)
        let cases = [(1, 1), (2, 2), (3, 4), (4, 4), (5, 4)];
        for (attempt, expected) in cases {
            let backoff = std::cmp::min(1u64 << ((attempt - 1).min(2) as u32), 4);
            assert_eq!(
                backoff, expected,
                "attempt {attempt}: expected {expected}s, got {backoff}s"
            );
        }
    }

    #[tokio::test]
    async fn test_wifi_device_cache_insert_and_remove() {
        let state = WifiDiscoveryState::new();

        // Insert a device
        state.device_cache.lock().await.insert(
            "OpenMirror-Pixel8".to_string(),
            "192.168.1.5:7200".to_string(),
        );

        // Verify lookup
        let addr = state
            .device_cache
            .lock()
            .await
            .get("OpenMirror-Pixel8")
            .cloned();
        assert_eq!(addr, Some("192.168.1.5:7200".to_string()));

        // Remove device
        state.device_cache.lock().await.remove("OpenMirror-Pixel8");
        let addr = state
            .device_cache
            .lock()
            .await
            .get("OpenMirror-Pixel8")
            .cloned();
        assert_eq!(addr, None);
    }

    #[tokio::test]
    async fn test_wifi_device_cache_clear() {
        let state = WifiDiscoveryState::new();

        // Insert multiple devices
        {
            let mut cache = state.device_cache.lock().await;
            cache.insert("device1".to_string(), "10.0.0.1:7200".to_string());
            cache.insert("device2".to_string(), "10.0.0.2:7200".to_string());
        }
        assert_eq!(state.device_cache.lock().await.len(), 2);

        // Clear
        state.device_cache.lock().await.clear();
        assert_eq!(state.device_cache.lock().await.len(), 0);
    }
}
