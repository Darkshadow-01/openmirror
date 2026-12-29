// Native OS integration for the desktop clipboard and notifications.
// Linux/WebKitGTK uses arboard (X11/Wayland clipboard) and notify-rust over
// the freedesktop notification D-Bus service. History stays RAM-only in the
// frontend store; nothing here persists user content.

use std::sync::Mutex;

use tauri::State;

use openmirror_core::protocol::control::validate_clipboard_text;

const NOTIFICATION_PERMISSION_DEFAULT: &str = "default";
const NOTIFICATION_PERMISSION_GRANTED: &str = "granted";
const NOTIFICATION_PERMISSION_UNSUPPORTED: &str = "unsupported";

const MAX_APP_NAME_BYTES: usize = 128;
const MAX_TITLE_BYTES: usize = 512;
const MAX_BODY_BYTES: usize = 4096;

/// Process-lifetime notification permission state. On Linux there is no OS
/// permission prompt for desktop notifications, so "Enable" is the user's
/// opt-in and the grant is confirmed by probing the notification service.
pub struct NativeOsState {
    permission: Mutex<String>,
}

impl NativeOsState {
    pub fn new() -> Self {
        Self {
            permission: Mutex::new(NOTIFICATION_PERMISSION_DEFAULT.to_string()),
        }
    }

    fn permission(&self) -> String {
        self.permission
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn set_permission(&self, value: &str) -> String {
        *self.permission.lock().unwrap_or_else(|e| e.into_inner()) = value.to_string();
        value.to_string()
    }
}

impl Default for NativeOsState {
    fn default() -> Self {
        Self::new()
    }
}

fn validate_notification_fields(app_name: &str, title: &str, body: &str) -> Result<(), String> {
    if app_name.trim().is_empty() {
        return Err("notification app name must not be empty".into());
    }
    if title.trim().is_empty() {
        return Err("notification title must not be empty".into());
    }
    if app_name.len() > MAX_APP_NAME_BYTES {
        return Err(format!("notification app name exceeds {MAX_APP_NAME_BYTES} bytes"));
    }
    if title.len() > MAX_TITLE_BYTES {
        return Err(format!("notification title exceeds {MAX_TITLE_BYTES} bytes"));
    }
    if body.len() > MAX_BODY_BYTES {
        return Err(format!("notification body exceeds {MAX_BODY_BYTES} bytes"));
    }
    if app_name.contains('\0') || title.contains('\0') || body.contains('\0') {
        return Err("notification text must not contain NUL".into());
    }
    Ok(())
}

fn ensure_notification_allowed(state: &NativeOsState) -> Result<(), String> {
    if state.permission() == NOTIFICATION_PERMISSION_GRANTED {
        Ok(())
    } else {
        Err("desktop notification permission is not granted".into())
    }
}

/// Read the OS clipboard as UTF-8 text (native arboard; no WebView clipboard
/// permission prompt applies).
#[tauri::command]
#[specta::specta]
pub async fn read_clipboard_text() -> Result<String, String> {
    let text = tokio::task::spawn_blocking(|| {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|e| format!("clipboard access failed: {e}"))?;
        clipboard
            .get_text()
            .map_err(|e| format!("clipboard read failed: {e}"))
    })
    .await
    .map_err(|e| format!("clipboard task failed: {e}"))??;
    if text.is_empty() {
        return Ok(text);
    }
    validate_clipboard_text(&text).map_err(|e| e.to_string())?;
    Ok(text)
}

/// Write UTF-8 clipboard text to the OS clipboard.
#[tauri::command]
#[specta::specta]
pub async fn write_clipboard_text(text: String) -> Result<(), String> {
    validate_clipboard_text(&text).map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|e| format!("clipboard access failed: {e}"))?;
        clipboard
            .set_text(text)
            .map_err(|e| format!("clipboard write failed: {e}"))
    })
    .await
    .map_err(|e| format!("clipboard task failed: {e}"))?
}

/// Current notification permission status for this process:
/// `default`, `granted`, `denied` or `unsupported`.
#[tauri::command]
#[specta::specta]
pub fn notification_permission(state: State<'_, NativeOsState>) -> Result<String, String> {
    Ok(state.permission())
}

/// Explicitly enable desktop notifications. Probes the platform notification
/// service and records whether it is available.
#[tauri::command]
#[specta::specta]
pub async fn request_notification_permission(
    state: State<'_, NativeOsState>,
) -> Result<String, String> {
    let available = tokio::task::spawn_blocking(|| {
        notify_rust::get_server_information().map(|_| ()).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("notification probe task failed: {e}"))?;
    match available {
        Ok(()) => Ok(state.set_permission(NOTIFICATION_PERMISSION_GRANTED)),
        Err(_) => Ok(state.set_permission(NOTIFICATION_PERMISSION_UNSUPPORTED)),
    }
}

/// Show a native desktop notification. Requires the user to have enabled
/// notifications in this process. Linux has no OS quick-reply action wired, so
/// replies stay in the OpenMirror in-app field over the encrypted LAN channel.
#[tauri::command]
#[specta::specta]
pub async fn show_native_notification(
    app_name: String,
    title: String,
    body: String,
    state: State<'_, NativeOsState>,
) -> Result<(), String> {
    validate_notification_fields(&app_name, &title, &body)?;
    ensure_notification_allowed(&state)?;
    // shortcut: no OS notification action/quick-reply; in-app reply only.
    tokio::task::spawn_blocking(move || {
        notify_rust::Notification::new()
            .appname("OpenMirror")
            .summary(&format!("{app_name}: {title}"))
            .body(&body)
            .show()
            .map(|_| ())
            .map_err(|e| format!("desktop notification failed: {e}"))
    })
    .await
    .map_err(|e| format!("notification task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_fields_are_bounded_and_non_empty() {
        assert!(validate_notification_fields("Messages", "Ann", "dinner?").is_ok());
        assert!(validate_notification_fields("", "Ann", "x").is_err());
        assert!(validate_notification_fields("Messages", " ", "x").is_err());
        assert!(validate_notification_fields("Messages", "Ann", "bad\0").is_err());
        assert!(
            validate_notification_fields("Messages", &"t".repeat(MAX_TITLE_BYTES + 1), "x")
                .is_err()
        );
        assert!(
            validate_notification_fields("Messages", "Ann", &"b".repeat(MAX_BODY_BYTES + 1))
                .is_err()
        );
    }

    #[test]
    fn notification_permission_starts_default_and_gates_showing() {
        let state = NativeOsState::new();
        assert_eq!(state.permission(), "default");
        assert!(ensure_notification_allowed(&state).is_err());
        assert_eq!(state.set_permission("granted"), "granted");
        assert!(ensure_notification_allowed(&state).is_ok());
        assert_eq!(
            state.set_permission(NOTIFICATION_PERMISSION_UNSUPPORTED),
            "unsupported"
        );
        assert!(ensure_notification_allowed(&state).is_err());
    }
}
