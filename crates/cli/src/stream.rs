// ponytail: uses system ffplay instead of ffmpeg-next + winit + softbuffer
// install: sudo pacman -S ffmpeg  (or brew install ffmpeg / choco install ffmpeg)

use openmirror_core::transport::adb;
use openmirror_core::transport::encrypted_stream;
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
        adb::forward(&format!("tcp:{port}"), &format!("tcp:{port}")).await?;
        // P2 (council F2): the session path is always E2E-encrypted — the
        // X25519 handshake runs here and frames are decrypted before ffplay.
        let (mut reader, _writer, sas) =
            encrypted_stream::connect_and_split(port, "cli-stream").await?;
        println!("SAS: {sas} — compare with the notification on the device");
        loop {
            let (_seq, _ts, _width, _height, _keyframe, data) = reader.read_frame().await?;
            stdin.write_all(&data)?;
        }
    })
}
