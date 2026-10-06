// Recording module - captures H.264 stream to MP4 file
// ponytail: uses system ffmpeg instead of ffmpeg-next crate

use std::path::PathBuf;
use std::process::Stdio;
use tokio::process::Command;

/// Records the session by piping raw Annex-B H.264 bytes to a system
/// `ffmpeg` child (`-f h264 -i pipe:0 -c:v copy`, no re-encode).
///
/// F4.10 capture purity: the bytes passed to [`Recorder::write_frame`] are the
/// raw device frames straight off the transport. The WebView presentation
/// (backdrop / bezel / scale, Mirror View plan F4.9/F4.10) exists only in the
/// WebView and must NEVER be composited into this path. Pinned by
/// `test_recorder_stdin_receives_annex_b_nal_bytes`.
pub struct Recorder {
    child: Option<tokio::process::Child>,
    stdin: Option<tokio::process::ChildStdin>,
    output_path: PathBuf,
}

impl Recorder {
    pub fn new(output_path: PathBuf) -> Self {
        Self {
            child: None,
            stdin: None,
            output_path,
        }
    }

    pub async fn start(&mut self) -> Result<(), String> {
        if self.child.is_some() {
            return Err("Already recording".into());
        }

        let mut child = Command::new("ffmpeg")
            .args([
                "-y", // Overwrite output
                "-f",
                "h264", // Input format
                "-i",
                "pipe:0", // Read from stdin
                "-c:v",
                "copy", // Copy codec (no re-encode)
                "-movflags",
                "+faststart", // MP4 optimization
                self.output_path.to_str().unwrap(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("ffmpeg not found (install ffmpeg): {e}"))?;

        let stdin = child.stdin.take();

        self.child = Some(child);
        self.stdin = stdin;

        tracing::info!(
            "[recorder] started recording to {}",
            self.output_path.display()
        );
        Ok(())
    }

    pub async fn write_frame(&mut self, data: &[u8]) -> Result<(), String> {
        if let Some(stdin) = &mut self.stdin {
            use tokio::io::AsyncWriteExt;
            stdin
                .write_all(data)
                .await
                .map_err(|e| format!("Write error: {e}"))?;
        }
        Ok(())
    }

    pub async fn stop(&mut self) -> Result<(), String> {
        if let Some(mut child) = self.child.take() {
            // Close stdin to signal EOF to ffmpeg
            drop(self.stdin.take());

            // Wait for ffmpeg to finish (async, non-blocking)
            let status = child.wait().await.map_err(|e| format!("Wait error: {e}"))?;

            if !status.success() {
                return Err(format!("ffmpeg exited with status: {}", status));
            }

            tracing::info!("[recorder] stopped recording");
            Ok(())
        } else {
            Err("Not recording".into())
        }
    }

    pub fn output_path(&self) -> &PathBuf {
        &self.output_path
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// F4.10 capture purity pin (Mirror View plan D5.3): the bytes handed to
    /// `write_frame` reach the ffmpeg child's stdin byte-for-byte — raw
    /// Annex-B NALs of frame size, no wrapping and no re-encoding. Presentation
    /// (backdrop / bezel) lives only in the WebView and can never enter the
    /// recorded stream, because nothing but the frame loop writes this stdin.
    #[tokio::test]
    async fn test_recorder_stdin_receives_annex_b_nal_bytes() {
        let dir = tempfile::tempdir().expect("tempdir");

        // Fake ffmpeg: dump stdin verbatim to a file and exit 0.
        // No system ffmpeg needed; PATH below shadows only `ffmpeg`.
        let fake_ffmpeg = dir.path().join("ffmpeg");
        let dump = dir.path().join("stdin.bin");
        std::fs::write(
            &fake_ffmpeg,
            format!("#!/bin/sh\nexec cat > '{}'\n", dump.display()),
        )
        .expect("write fake ffmpeg");
        let mut perms = std::fs::metadata(&fake_ffmpeg).expect("stat").permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&fake_ffmpeg, perms).expect("chmod");

        let old_path = std::env::var("PATH").unwrap_or_default();
        std::env::set_var("PATH", format!("{}:{}", dir.path().display(), old_path));

        let mut recorder = Recorder::new(dir.path().join("out.mp4"));
        let start_result = recorder.start().await;
        // The child has resolved `ffmpeg` off the mutated PATH — restore before
        // anything can panic, so the process-global window stays minimal.
        std::env::set_var("PATH", old_path);
        start_result.expect("spawn fake ffmpeg");

        // Two Annex-B NALs as the frame loop feeds them: start code + payload.
        let sps: &[u8] = &[0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1e, 0xa9];
        let mut idr = vec![0, 0, 0, 1, 0x65u8];
        idr.extend_from_slice(&[0xAAu8; 4096]);

        recorder.write_frame(sps).await.expect("write sps");
        recorder.write_frame(&idr).await.expect("write idr");
        recorder.stop().await.expect("fake ffmpeg exits 0");

        let mut expected = sps.to_vec();
        expected.extend_from_slice(&idr);
        let received = std::fs::read(&dump).expect("read stdin dump");
        assert_eq!(
            received, expected,
            "ffmpeg stdin must receive exactly the Annex-B NAL bytes written"
        );
    }
}
