use openmirror_core::protocol::control::{clipboard_text_sha256_hex, validate_clipboard_text};

use super::ContinuityState;

impl ContinuityState {
    pub(super) fn note_outgoing_clipboard(&self, text: &str) {
        *self
            .last_clipboard_hash
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(clipboard_text_sha256_hex(text));
    }

    /// §4 echo-loop guard: drop an incoming payload whose text matches what we
    /// just sent (RAM-only hash, never persisted).
    pub(super) fn accept_incoming_clipboard(&self, text: &str) -> bool {
        let hash = clipboard_text_sha256_hex(text);
        let mut last = self
            .last_clipboard_hash
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if last.as_deref() == Some(hash.as_str()) {
            return false;
        }
        *last = Some(hash);
        true
    }
}

/// Validate the UI's `{ text, sha256 }` pair before shipping clipboard over
/// LAN: the digest must be the real SHA-256 of the UTF-8 text.
pub fn validate_clipboard_sync(text: &str, sha256: &str) -> Result<(), String> {
    validate_clipboard_text(text).map_err(|e| e.to_string())?;
    let digest = sha256.trim().to_ascii_lowercase();
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("sha256 must be 64 hex characters".into());
    }
    if digest != clipboard_text_sha256_hex(text) {
        return Err("sha256 does not match the clipboard text".into());
    }
    Ok(())
}
