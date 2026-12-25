// Command modules: re-exports and shared state types.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use tokio::sync::Mutex;

use openmirror_core::protocol::control::ControlEvent;
use openmirror_core::storage::Database;

pub mod audio;
pub mod continuity;
pub mod device;
pub mod devices;
pub mod diagnostics;
pub mod input;
pub mod lan;
pub mod session;
pub mod settings;

pub use audio::*;
pub use continuity::*;
pub use device::*;
pub use devices::*;
pub use diagnostics::*;
pub use input::*;
pub use lan::*;
pub use session::*;
pub use settings::*;

use std::sync::LazyLock;
pub static ACTIVE_SERIALS: LazyLock<std::sync::Mutex<HashSet<String>>> =
    LazyLock::new(|| std::sync::Mutex::new(HashSet::new()));

/// Encrypted control sender over the USB encrypted stream.
pub enum ControlSender {
    Usb(Arc<openmirror_core::transport::encrypted_stream::ControlWriter>),
}

impl ControlSender {
    pub async fn send_control_event(&self, event: &ControlEvent) -> Result<(), String> {
        match self {
            ControlSender::Usb(writer) => {
                writer.send_control(event).await.map_err(|e| e.to_string())
            }
        }
    }

    /// Apply validated video quality settings over the active USB leg (#101).
    pub async fn send_video_settings(
        &self,
        settings: &openmirror_core::protocol::continuity::VideoSettings,
    ) -> Result<(), String> {
        match self {
            ControlSender::Usb(writer) => writer
                .send_video_settings(settings)
                .await
                .map_err(|e| e.to_string()),
        }
    }
}

pub struct DatabaseState {
    pub db: Mutex<Option<Database>>,
}

pub struct SessionState {
    /// Track touch-down positions per pointer for tap vs swipe detection.
    pub touch_starts: Mutex<HashMap<(String, i32), (f32, f32)>>,
    /// Last mapped position of each active multi-touch pointer (for cancel).
    pub multi_touch_pointers: Mutex<HashMap<(String, i32), (f32, f32)>>,
    /// Cached device resolution (width, height) from `adb shell wm size`.
    pub resolution: Mutex<Option<(u32, u32)>>,
    /// Active reader task handle for cleanup on session stop.
    pub reader_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Whether user has verified the SAS fingerprint.
    pub sas_verified: Mutex<bool>,
    /// Encrypted control sender for the active session.
    pub control_sender: Mutex<Option<ControlSender>>,
    /// Shell-UID injector helper `adb shell` child, kept alive for the app's
    /// lifetime and replaced on each deploy.
    pub injector_child: Mutex<Option<tokio::process::Child>>,
    /// Active USB session forward port for diagnostics.
    pub active_port: Mutex<Option<u16>>,
    /// Most recent stable USB session error slug for diagnostics.
    pub last_error: Mutex<Option<String>>,
}

impl SessionState {
    pub fn new() -> Self {
        Self {
            touch_starts: Mutex::new(HashMap::new()),
            multi_touch_pointers: Mutex::new(HashMap::new()),
            resolution: Mutex::new(None),
            reader_task: Mutex::new(None),
            sas_verified: Mutex::new(false),
            control_sender: Mutex::new(None),
            injector_child: Mutex::new(None),
            active_port: Mutex::new(None),
            last_error: Mutex::new(None),
        }
    }

    pub async fn set_resolution(&self, w: u32, h: u32) {
        *self.resolution.lock().await = Some((w, h));
    }

    pub async fn set_active_port(&self, port: Option<u16>) {
        *self.active_port.lock().await = port;
    }

    pub async fn active_port(&self) -> Option<u16> {
        *self.active_port.lock().await
    }

    pub async fn set_last_error(&self, code: &str) {
        *self.last_error.lock().await = Some(code.to_string());
    }

    pub async fn clear_last_error(&self) {
        *self.last_error.lock().await = None;
    }

    pub async fn last_error(&self) -> Option<String> {
        self.last_error.lock().await.clone()
    }
}

impl DatabaseState {
    pub fn new() -> Self {
        Self {
            db: Mutex::new(None),
        }
    }

    pub async fn init(&self) -> Result<(), String> {
        let db_path = dirs::data_local_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("."))
            .join("openmirror")
            .join("app.db");

        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }

        let db = Database::new(db_path).map_err(|e| e.to_string())?;
        *self.db.lock().await = Some(db);
        Ok(())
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
    #[test]
    fn test_backoff_calculation() {
        let cases = [(1, 1), (2, 2), (3, 4), (4, 4), (5, 4)];
        for (attempt, expected) in cases {
            let backoff = std::cmp::min(1u64 << ((attempt - 1).min(2) as u32), 4);
            assert_eq!(backoff, expected, "attempt {attempt}");
        }
    }
}
