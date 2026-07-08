// Handshake types: handshake frame, capability flags.

use serde::{Serialize, Deserialize};

pub mod capabilities {
    pub const VIDEO: u32 = 1 << 0;
    pub const CONTROL: u32 = 1 << 1;
}

/// Handshake payload sent in the initial frame exchange.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HandshakePayload {
    pub version: u32,
    pub public_key: Vec<u8>,
    pub capabilities: u32,
    pub device_info: String,
    pub session_id: String,
}
