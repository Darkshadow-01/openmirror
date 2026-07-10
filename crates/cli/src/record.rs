// Recording module - captures H.264 stream to MP4 file
// ponytail: uses system ffmpeg instead of ffmpeg-next crate

use std::io::Write;
use std::process::{Command, Stdio};
use std::path::Path;
use openmirror_core::transport::adb;
use openmirror_core::transport::raw_video::RawVideoStream;
use openmirror_core::protocol::frame::FramePayload;

pub fn record(serial: &str, port: u16, output: &Path, duration_secs: u32) -> anyhow::Result<()> {
    let mut child = Command::new("ffmpeg")
        .args([
            "-y",                          // Overwrite output
            "-f", "h264",                  // Input format
            "-i", "pipe:0",                // Read from stdin
            "-c:v", "copy",                // Copy codec (no re-encode)
            "-t", &duration_secs.to_string(), // Duration limit
            "-movflags", "+faststart",     // MP4 optimization
            output.to_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| anyhow::anyhow!("ffmpeg not found (install ffmpeg): {e}"))?;

    let mut stdin = child.stdin.take().unwrap();
    let stderr = child.stderr.take();

    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        adb::forward(&format!("tcp:{port}"), "localabstract:openmirror").await?;
        let mut stream = RawVideoStream::connect(port).await?;
        
        println!("Recording for {} seconds...", duration_secs);
        let start = std::time::Instant::now();
        
        loop {
            let elapsed = start.elapsed().as_secs();
            if elapsed >= duration_secs as u64 {
                break;
            }
            
            match stream.read_frame().await {
                Ok(frame) => {
                    if let FramePayload::Video(vf) = frame.payload {
                        if let Err(e) = stdin.write_all(&vf.data.data) {
                            eprintln!("Write error: {e}");
                            break;
                        }
                    }
                }
                Err(e) => {
                    eprintln!("Read error: {e}");
                    break;
                }
            }
        }
        
        drop(stdin);
        
        // Wait for ffmpeg to finish
        let status = child.wait()?;
        if !status.success() {
            if let Some(stderr) = stderr {
                let mut err_output = String::new();
                let mut reader = std::io::BufReader::new(stderr);
                std::io::Read::read_to_string(&mut reader, &mut err_output)?;
                anyhow::bail!("ffmpeg failed: {}", err_output);
            }
        }
        
        println!("Recording saved to {}", output.display());
        Ok(())
    })
}
