// Encrypted Mirror Notification payload carried in FrameKind::Notification frames.
// See docs/protocol-v1.md ("Mirror Notifications").

use serde::{Deserialize, Serialize};

use crate::error::ProtocolError;

pub const NOTIFICATION_VERSION: u8 = 1;

/// Plaintext payload of a `Notification` frame: app label, title, and text only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotificationPayload {
    pub version: u8,
    pub app_label: String,
    pub title: String,
    pub text: String,
}

impl NotificationPayload {
    pub fn new(
        app_label: impl Into<String>,
        title: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            version: NOTIFICATION_VERSION,
            app_label: app_label.into(),
            title: title.into(),
            text: text.into(),
        }
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.version != NOTIFICATION_VERSION {
            return Err(ProtocolError::UnsupportedVersion(self.version));
        }
        Ok(())
    }
}

pub fn encode_notification(payload: &NotificationPayload) -> Result<Vec<u8>, ProtocolError> {
    payload.validate()?;
    Ok(serde_json::to_vec(payload)?)
}

pub fn decode_notification(bytes: &[u8]) -> Result<NotificationPayload, ProtocolError> {
    let payload: NotificationPayload = serde_json::from_slice(bytes).map_err(|err| {
        ProtocolError::MalformedFrame(format!("invalid notification payload: {err}"))
    })?;
    payload.validate()?;
    Ok(payload)
}
