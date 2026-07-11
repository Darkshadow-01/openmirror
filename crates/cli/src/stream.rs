// ponytail: uses system ffplay instead of ffmpeg-next + winit + softbuffer
// install: sudo pacman -S ffmpeg  (or brew install ffmpeg / choco install ffmpeg)

use openmirror_core::protocol::frame::FramePayload;
use openmirror_core::transport::adb;
use openmirror_core::transport::raw_video::RawVideoStream;
use std::io::Write;
use std::process::{Command, Stdio};

pub fn start(_serial: &str, port: u16) -> anyhow::Result<()> {
    let mut child = Command::new("ffplay")
        .args(["-framerate", "60", "-infbuf", "-"])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| anyhow::anyhow!("ffplay not found (install ffmpeg): {e}"))?;
    let mut stdin = child.stdin.take().unwrap();

    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        adb::forward(&format!("tcp:{port}"), "localabstract:openmirror").await?;
        let mut stream = RawVideoStream::connect(port).await?;
        loop {
            let frame = stream.read_frame().await?;
            if let FramePayload::Video(vf) = frame.payload {
                // ponytail: no encryption in Phase 2 — Ciphertext.data is raw H.264
                stdin.write_all(&vf.data.data)?;
            }
        }
    })
}
