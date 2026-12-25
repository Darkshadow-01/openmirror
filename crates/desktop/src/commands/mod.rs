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

/// Bundled APK path relative to Tauri's `resource_dir()` in release installers
/// (matches `bundle.resources` in `tauri.release.*.conf.json`).
pub const BUNDLED_APK_REL: &str = "android/server-apk.apk";

/// Resolve the Android server APK path.
/// Priority: `OPENMIRROR_APK_PATH` override → installed resource (signed
/// release APK) → local dev build outputs (debug, then signed release).
pub fn resolve_apk_path(
    resource_dir: Option<&std::path::Path>,
) -> Result<std::path::PathBuf, String> {
    let env_path = std::env::var("OPENMIRROR_APK_PATH")
        .ok()
        .map(std::path::PathBuf::from);
    let bundled = resource_dir.map(|dir| dir.join(BUNDLED_APK_REL));
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let dev = [
        manifest_dir
            .join("../../android-server/server-apk/build/outputs/apk/debug/server-apk-debug.apk"),
        manifest_dir.join(
            "../../android-server/server-apk/build/outputs/apk/release/server-apk-release.apk",
        ),
    ];
    resolve_apk_path_from(env_path, bundled, &dev)
}

fn resolve_apk_path_from(
    env_path: Option<std::path::PathBuf>,
    bundled: Option<std::path::PathBuf>,
    dev_candidates: &[std::path::PathBuf],
) -> Result<std::path::PathBuf, String> {
    if let Some(path) = env_path {
        return if path.is_file() {
            Ok(path)
        } else {
            Err(format!(
                "OPENMIRROR_APK_PATH set to '{}' but file not found",
                path.display()
            ))
        };
    }
    if let Some(path) = bundled {
        if path.is_file() {
            return Ok(path);
        }
    }
    if let Some(path) = dev_candidates.iter().find(|p| p.is_file()) {
        return Ok(path.clone());
    }
    Err(format!(
        "APK not found as bundled resource or dev build (tried {}). \
         Build: cd android-server && bash build-apk.sh release, \
         or set OPENMIRROR_APK_PATH env var",
        dev_candidates
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_backoff_calculation() {
        let cases = [(1, 1), (2, 2), (3, 4), (4, 4), (5, 4)];
        for (attempt, expected) in cases {
            let backoff = std::cmp::min(1u64 << ((attempt - 1).min(2) as u32), 4);
            assert_eq!(backoff, expected, "attempt {attempt}");
        }
    }

    #[test]
    fn resolve_apk_prefers_env_then_bundled_then_dev() {
        let dir = tempfile::tempdir().unwrap();
        let env_apk = dir.path().join("env.apk");
        let bundled = dir.path().join(BUNDLED_APK_REL);
        let dev = dir.path().join("dev.apk");
        fs::create_dir_all(bundled.parent().unwrap()).unwrap();
        fs::write(&env_apk, b"env").unwrap();
        fs::write(&bundled, b"release").unwrap();
        fs::write(&dev, b"dev").unwrap();

        assert_eq!(
            resolve_apk_path_from(Some(env_apk.clone()), Some(bundled.clone()), &[dev.clone()])
                .unwrap(),
            env_apk
        );
        assert_eq!(
            resolve_apk_path_from(None, Some(bundled.clone()), &[dev.clone()]).unwrap(),
            bundled
        );
        assert_eq!(
            resolve_apk_path_from(None, Some(dir.path().join("missing.apk")), &[dev.clone()])
                .unwrap(),
            dev
        );
        let missing_env = dir.path().join("missing-env.apk");
        assert!(
            resolve_apk_path_from(Some(missing_env), Some(bundled), &[dev])
                .unwrap_err()
                .contains("OPENMIRROR_APK_PATH")
        );
        let err = resolve_apk_path_from(
            None,
            Some(dir.path().join("missing.apk")),
            &[dir.path().join("no-debug.apk")],
        )
        .unwrap_err();
        assert!(err.contains("no-debug.apk"), "{err}");
    }
}
