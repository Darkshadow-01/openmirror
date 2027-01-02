//! VA-API H.264 decode on Linux, through `kodecs-vaapi` (safe bindings, libva
//! loaded at runtime). Output is NV12 converted to RGBA for the Host.

use kodecs_vaapi::decode::{Config, Decoder};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use super::{chroma_offsets, write_rgb_pair, DecodedFrame, VideoDecoder};
use openmirror_core::video::VideoPacket;

pub const HARDWARE_NAME: &str = "VA-API";
/// Documented decode deadline; a synchronous libva call cannot be cancelled, so a
/// caller gives up at this deadline and FallbackH264Decoder switches to software.
pub const HARDWARE_DEADLINE: Duration = Duration::from_millis(500);

pub fn open_hardware_h264() -> Result<Box<dyn VideoDecoder>, String> {
    let worker = VaapiWorker::spawn()?;
    Ok(Box::new(VaapiH264Decoder { worker }))
}

struct VaapiH264Decoder {
    worker: VaapiWorker,
}

impl VideoDecoder for VaapiH264Decoder {
    fn configure(&mut self, config: &VideoPacket) -> Result<(), String> {
        self.worker.configure(config.clone())
    }

    fn decode(&mut self, frame: &VideoPacket) -> Result<Option<DecodedFrame>, String> {
        self.worker.decode(frame.clone())
    }

    fn reset(&mut self) {
        self.worker.reset();
    }
}

enum Command {
    Configure(VideoPacket),
    Decode(VideoPacket),
    Reset,
}

enum Reply {
    Ready(Result<(), String>),
    Configure(Result<(), String>),
    Decode(Result<Option<DecodedFrame>, String>),
}

struct VaapiWorker {
    tx: Sender<Command>,
    rx: Receiver<Reply>,
    deadline: Duration,
}

impl VaapiWorker {
    fn spawn() -> Result<Self, String> {
        let (tx, command_rx) = mpsc::channel();
        let (reply_tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("openmirror-vaapi".into())
            .spawn(move || worker_main(command_rx, reply_tx))
            .map_err(|err| format!("VA-API H.264 worker failed to start: {err}"))?;
        let worker = Self {
            tx,
            rx,
            deadline: HARDWARE_DEADLINE,
        };
        match worker.receive()? {
            Reply::Ready(result) => result.map(|()| worker),
            _ => Err("VA-API H.264 worker sent an unexpected handshake".into()),
        }
    }

    fn receive(&self) -> Result<Reply, String> {
        match self.rx.recv_timeout(self.deadline) {
            Ok(reply) => Ok(reply),
            Err(RecvTimeoutError::Timeout) => Err(format!(
                "VA-API H.264 decode timed out after {} ms",
                self.deadline.as_millis()
            )),
            Err(RecvTimeoutError::Disconnected) => {
                Err("VA-API H.264 worker stopped unexpectedly".into())
            }
        }
    }

    fn configure(&self, config: VideoPacket) -> Result<(), String> {
        self.tx
            .send(Command::Configure(config))
            .map_err(|_| "VA-API H.264 worker stopped unexpectedly".to_string())?;
        match self.receive()? {
            Reply::Configure(result) => result,
            _ => Err("VA-API H.264 worker sent an unexpected reply".into()),
        }
    }

    fn decode(&self, frame: VideoPacket) -> Result<Option<DecodedFrame>, String> {
        self.tx
            .send(Command::Decode(frame))
            .map_err(|_| "VA-API H.264 worker stopped unexpectedly".to_string())?;
        match self.receive()? {
            Reply::Decode(result) => result,
            _ => Err("VA-API H.264 worker sent an unexpected reply".into()),
        }
    }

    fn reset(&self) {
        let _ = self.tx.send(Command::Reset);
    }
}

fn worker_main(command_rx: Receiver<Command>, reply_tx: Sender<Reply>) {
    let mut core = match VaapiCore::open() {
        Ok(core) => core,
        Err(err) => {
            let _ = reply_tx.send(Reply::Ready(Err(err)));
            return;
        }
    };
    if reply_tx.send(Reply::Ready(Ok(()))).is_err() {
        return;
    }
    while let Ok(command) = command_rx.recv() {
        let reply = match command {
            Command::Configure(config) => Reply::Configure(core.configure(&config)),
            Command::Decode(frame) => Reply::Decode(core.decode(&frame)),
            Command::Reset => {
                core.reset();
                continue;
            }
        };
        if reply_tx.send(reply).is_err() {
            break;
        }
    }
}

struct VaapiCore {
    decoder: Option<Decoder>,
    nv12: Vec<u8>,
}

impl VaapiCore {
    fn open() -> Result<Self, String> {
        let decoder = Decoder::new(Config::new())
            .map_err(|err| format!("VA-API H.264 probe failed: {err}"))?;
        Ok(Self {
            decoder: Some(decoder),
            nv12: Vec::new(),
        })
    }

    fn reopen(&mut self) -> Result<&mut Decoder, String> {
        if self.decoder.is_none() {
            let decoder = Decoder::new(Config::new())
                .map_err(|err| format!("VA-API H.264 reopen failed: {err}"))?;
            self.decoder = Some(decoder);
        }
        Ok(self.decoder.as_mut().expect("decoder was opened"))
    }

    fn configure(&mut self, config: &VideoPacket) -> Result<(), String> {
        self.decoder = None;
        let decoder = self.reopen()?;
        // Parameter sets alone are a valid VA-API access unit.
        decoder
            .submit(&config.data, 0)
            .map_err(|err| format!("VA-API H.264 config rejected: {err}"))
    }

    fn decode(&mut self, frame: &VideoPacket) -> Result<Option<DecodedFrame>, String> {
        if self.decoder.is_none() {
            let decoder = Decoder::new(Config::new())
                .map_err(|err| format!("VA-API H.264 reopen failed: {err}"))?;
            self.decoder = Some(decoder);
        }
        let decoder = self.decoder.as_mut().expect("decoder was opened");
        let nv12 = &mut self.nv12;
        decoder
            .submit(&frame.data, frame.timestamp_us)
            .map_err(|err| format!("VA-API H.264 decode failed: {err}"))?;
        let mut latest = None;
        while let Some(decoded) = decoder
            .receive(nv12)
            .map_err(|err| format!("VA-API H.264 output failed: {err}"))?
        {
            latest = Some(decoded);
        }
        let Some(decoded) = latest else {
            return Ok(None);
        };
        let rgba = nv12_to_rgba(decoded.width, decoded.height, nv12)?;
        Ok(Some(DecodedFrame {
            width: decoded.width,
            height: decoded.height,
            rotation_quarter_turns: frame.rotation_quarter_turns,
            sequence: frame.sequence,
            timestamp_us: frame.timestamp_us,
            rgba,
        }))
    }

    fn reset(&mut self) {
        self.decoder = None;
        self.nv12.clear();
    }
}

/// BT.601 limited-range NV12 (tightly packed Y plane then interleaved UV) to RGBA8888.
fn nv12_to_rgba(width: u32, height: u32, data: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err(format!(
            "unsupported NV12 dimensions {width}x{height} (need nonzero even size)"
        ));
    }
    let (w, h) = (width as usize, height as usize);
    let expected = w * h * 3 / 2;
    if data.len() != expected {
        return Err(format!(
            "invalid NV12 frame length {} (expected {expected})",
            data.len()
        ));
    }
    let chroma_base = w * h;
    let mut rgba = vec![0u8; w * h * 4];
    let row_bytes = w * 4;
    let mut rows = rgba.chunks_exact_mut(row_bytes);
    for chroma_y in 0..h / 2 {
        let top = rows.next().expect("top row exists");
        let bottom = rows.next().expect("bottom row exists");
        let luma_top = &data[chroma_y * 2 * w..][..w];
        let luma_bottom = &data[(chroma_y * 2 + 1) * w..][..w];
        let uv_row = &data[chroma_base + chroma_y * w..][..w];
        for (((top_pair, bottom_pair), (top_luma, bottom_luma)), uv) in top
            .as_chunks_mut::<8>()
            .0
            .iter_mut()
            .zip(bottom.as_chunks_mut::<8>().0.iter_mut())
            .zip(
                luma_top
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .zip(luma_bottom.as_chunks::<2>().0),
            )
            .zip(uv_row.as_chunks::<2>().0)
        {
            let chroma = chroma_offsets(uv[0], uv[1]);
            write_rgb_pair(top_pair, *top_luma, chroma);
            write_rgb_pair(bottom_pair, *bottom_luma, chroma);
        }
    }
    Ok(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_enforces_decode_deadline_and_reports_timeout() {
        use openmirror_core::video::VideoPacketType;
        use std::time::Instant;

        assert_eq!(HARDWARE_DEADLINE, Duration::from_millis(500));
        let (tx, command_rx) = mpsc::channel();
        let (reply_tx, rx) = mpsc::channel();
        let fake = thread::spawn(move || {
            let _ = command_rx.recv();
            thread::sleep(Duration::from_millis(120));
            let _ = reply_tx.send(Reply::Decode(Err("late".into())));
        });
        let worker = VaapiWorker {
            tx,
            rx,
            deadline: Duration::from_millis(20),
        };
        let packet = VideoPacket {
            packet_type: VideoPacketType::Frame,
            keyframe: true,
            rotation_quarter_turns: 0,
            width: 16,
            height: 16,
            sequence: 1,
            timestamp_us: 0,
            data: vec![],
        };
        let started = Instant::now();
        let err = worker.decode(packet).unwrap_err();
        assert!(err.contains("timed out after 20 ms"), "{err}");
        assert!(started.elapsed() < Duration::from_millis(120));
        fake.join().unwrap();
    }

    #[test]
    fn nv12_to_rgba_primary_colors() {
        // 4x2: black, white, red, red per row; U/V shared by pixel pairs.
        let y = [16, 235, 81, 81, 16, 235, 81, 81];
        let uv = [128, 128, 90, 240];
        let mut data = y.to_vec();
        data.extend_from_slice(&uv);
        let rgba = nv12_to_rgba(4, 2, &data).unwrap();
        assert_eq!(&rgba[0..4], &[0, 0, 0, 255]);
        assert_eq!(&rgba[4..8], &[255, 255, 255, 255]);
        let red = &rgba[8..12];
        assert!(red[0] > 240 && red[1] < 15 && red[2] < 15 && red[3] == 255);
    }

    #[test]
    fn nv12_to_rgba_rejects_bad_dimensions_or_length() {
        assert!(nv12_to_rgba(3, 2, &[0; 9]).is_err());
        assert!(nv12_to_rgba(4, 2, &[0; 8]).is_err());
    }

    #[test]
    fn nv12_to_rgba_matches_scalar_reference() {
        use super::super::yuv_to_rgba_pixel;

        let width = 6;
        let height = 4;
        let mut data: Vec<u8> = (0..width * height)
            .map(|i| ((i * 37 + 11) % 256) as u8)
            .collect();
        for i in 0..width * height / 4 {
            data.push(((35 + i * 23) % 256) as u8);
            data.push(((225 + i * 29) % 256) as u8);
        }
        let rgba = nv12_to_rgba(width as u32, height as u32, &data).unwrap();
        let mut expected = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let uv = width * height + (y / 2) * width + (x / 2) * 2;
                expected.extend_from_slice(&yuv_to_rgba_pixel(
                    data[y * width + x],
                    data[uv],
                    data[uv + 1],
                ));
            }
        }
        assert_eq!(rgba, expected);
    }
}
