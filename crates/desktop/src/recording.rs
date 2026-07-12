// Recording module - captures H.264 stream to MP4 file
// ponytail: uses system ffmpeg instead of ffmpeg-next crate

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use tokio::process::Command;
use tokio::sync::Mutex;

pub struct Recorder {
    child: Option<tokio::process::Child>,
    stdin: Option<tokio::process::ChildStdin>,
    output_path: PathBuf,
    is_recording: Arc<Mutex<bool>>,
}

impl Recorder {
    pub fn new(output_path: PathBuf) -> Self {
        Self {
            child: None,
            stdin: None,
            output_path,
            is_recording: Arc::new(Mutex::new(false)),
        }
    }
    
    pub async fn start(&mut self) -> Result<(), String> {
        if self.child.is_some() {
            return Err("Already recording".into());
        }
        
        let mut child = Command::new("ffmpeg")
            .args([
                "-y",                          // Overwrite output
                "-f", "h264",                  // Input format
                "-i", "pipe:0",                // Read from stdin
                "-c:v", "copy",                // Copy codec (no re-encode)
                "-movflags", "+faststart",     // MP4 optimization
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
        
        let mut is_recording = self.is_recording.lock().await;
        *is_recording = true;
        
        tracing::info!("[recorder] started recording to {}", self.output_path.display());
        Ok(())
    }
    
    pub async fn write_frame(&mut self, data: &[u8]) -> Result<(), String> {
        if let Some(stdin) = &mut self.stdin {
            use tokio::io::AsyncWriteExt;
            stdin.write_all(data)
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
            let status = child.wait()
                .await
                .map_err(|e| format!("Wait error: {e}"))?;
            
            if !status.success() {
                return Err(format!("ffmpeg exited with status: {}", status));
            }
            
            let mut is_recording = self.is_recording.lock().await;
            *is_recording = false;
            
            tracing::info!("[recorder] stopped recording");
            Ok(())
        } else {
            Err("Not recording".into())
        }
    }
    
    #[allow(dead_code)]
    pub fn is_recording(&self) -> bool {
        self.stdin.is_some()
    }
    
    pub fn output_path(&self) -> &PathBuf {
        &self.output_path
    }
}
