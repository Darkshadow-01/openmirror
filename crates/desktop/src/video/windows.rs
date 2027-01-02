//! Windows hardware H.264 decode through Media Foundation MFTs.

use super::os_codec;
use super::VideoDecoder;

pub const HARDWARE_NAME: &str = "Media Foundation";

pub fn open_hardware_h264() -> Result<Box<dyn VideoDecoder>, String> {
    os_codec::open_hardware_h264()
}
