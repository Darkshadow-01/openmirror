pub mod adb;
pub mod bitrate;
pub mod broadcast;
pub mod encrypted_video;
pub mod lockdownd;
pub mod quic;
pub mod raw_video;
pub mod usb;
pub mod usbmuxd;

use crate::error::TransportError;
use crate::protocol::control::ControlEvent;
use async_trait::async_trait;

/// A received video frame: (seq, timestamp_us, width, height, is_keyframe, data).
pub type VideoFrameData = (u64, u64, u32, u32, bool, Vec<u8>);

/// Adaptive bitrate hint from the receiver.
#[derive(Debug, Clone)]
pub struct BitrateHint {
    pub max_bitrate_bps: u32,
}

/// Transport abstraction for USB and WiFi (QUIC) connections.
#[async_trait]
pub trait Transport: Send + Sync {
    /// Read the next video frame from the device.
    async fn read_video_frame(&mut self) -> Result<VideoFrameData, TransportError>;

    /// Send a control event to the device.
    async fn send_control(&self, event: &ControlEvent) -> Result<(), TransportError>;

    /// Send a bitrate hint to the device (for adaptive bitrate).
    async fn send_bitrate_hint(&self, _hint: BitrateHint) -> Result<(), TransportError> {
        // Default: no-op for transports that don't support it
        Ok(())
    }

    /// Check if the transport is still connected.
    fn is_connected(&self) -> bool;

    /// Disconnect and clean up.
    fn disconnect(&mut self);
}
