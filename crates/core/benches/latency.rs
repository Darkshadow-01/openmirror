// Latency bench harness — Mirror_View_Plan U3 / Implementation_Plan M10.
//
// Measures the off-device stages of the v1.0 latency budget on real product
// code (wire decode, AEAD decrypt + replay check, receive-path composition,
// and localhost transport lower bounds). Stages that need Android hardware
// (capture, MediaCodec encode, USB/adb forwarding, WiFi LAN RTT, H.264 decode)
// are NOT measured here and stay marked as targets / pending device run in
// docs/compatibility.md — never extrapolate end-to-end numbers from this.
//
// Usage:
//   cargo bench -p openmirror-core --bench latency             # full (local)
//   cargo bench -p openmirror-core --bench latency -- --quick  # CI smoke
//
// Prints progress lines, then one markdown table on stdout. No thresholds:
// CI runner timings are too noisy to gate on — the table is the artifact.

use std::sync::Arc;
use std::time::{Duration, Instant};

use openmirror_core::crypto::aead::{encrypt, Ciphertext, Nonce};
use openmirror_core::crypto::kdf::EncryptionKey;
use openmirror_core::protocol::frame::{Frame, FramePayload, FrameType, VideoFrame};
use openmirror_core::protocol::frame_codec::FrameDecoder;
use openmirror_core::protocol::replay_guard::ReplayGuard;
use openmirror_core::transport::common::decrypt_video_frame;

/// Device→desktop video AAD (wire-contract constant; `VIDEO_AAD` in
/// `transport::common` is private, the value is cross-language stable).
const VIDEO_AAD: &[u8] = b"openmirror-video";
/// `transport::common::VIDEO_STREAM_ID` — video stream for nonce derivation.
const VIDEO_STREAM_ID: u32 = 1;

/// ~32 KiB: average H.264 frame at ≈8 Mbps @ 30 fps (typical P-frame).
const PFRAME: usize = 32 * 1024;
/// ~256 KiB: periodic keyframe (every 30th frame) — the expensive receive case.
const KEYFRAME: usize = 256 * 1024;

struct Config {
    /// Timed samples per synchronous stage.
    n: usize,
    /// Untimed warmup calls per synchronous stage.
    warmup: usize,
    /// Timed samples for loopback transport stages (lockstep round trips).
    io_n: usize,
    mode: &'static str,
}

impl Config {
    fn from_args() -> Self {
        if std::env::args().any(|a| a == "--quick") {
            Self {
                n: 100,
                warmup: 10,
                io_n: 100,
                mode: "quick",
            }
        } else {
            Self {
                n: 2000,
                warmup: 50,
                io_n: 500,
                mode: "full",
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Stats {
    n: usize,
    min: f64,
    p50: f64,
    p95: f64,
    max: f64,
}

/// Sample stats in milliseconds; percentiles take the sorted sample at
/// index `round((n-1) * p)` — not strict nearest-rank, but applied
/// identically to every table, so the bias is immaterial across rows.
fn stats(samples: &[f64]) -> Stats {
    assert!(!samples.is_empty(), "no samples collected");
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).expect("NaN sample"));
    let at = |p: f64| {
        let idx = ((p * (sorted.len() - 1) as f64).round() as usize).min(sorted.len() - 1);
        sorted[idx]
    };
    Stats {
        n: sorted.len(),
        min: sorted[0],
        p50: at(0.5),
        p95: at(0.95),
        max: sorted[sorted.len() - 1],
    }
}

struct Row {
    stage: &'static str,
    payload: &'static str,
    stats: Stats,
}

/// Run a synchronous stage: `op` is timed per iteration and returns elapsed.
fn run_sync(cfg: &Config, mut op: impl FnMut() -> Duration) -> Vec<f64> {
    for _ in 0..cfg.warmup {
        op();
    }
    (0..cfg.n).map(|_| op().as_secs_f64() * 1000.0).collect()
}

/// bincode + 4-byte LE length prefix — the device→desktop wire format
/// (mirrors the unit-test encoder in `frame_codec`; the desktop only decodes).
fn encode_frame(frame: &Frame) -> Vec<u8> {
    let payload = bincode::serialize(frame).expect("serialize frame");
    let mut buf = Vec::with_capacity(4 + payload.len());
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buf.extend_from_slice(&payload);
    buf
}

fn video_frame(seq: u64, ciphertext: Ciphertext) -> Frame {
    Frame {
        frame_type: FrameType::VideoFrame,
        seq,
        timestamp_us: seq * 33_333,
        stream_id: VIDEO_STREAM_ID,
        payload: FramePayload::Video(VideoFrame {
            seq,
            timestamp_us: seq * 33_333,
            codec: 0,
            is_keyframe: seq.is_multiple_of(30),
            width: 1920,
            height: 1080,
            data: ciphertext,
        }),
    }
}

/// Real AEAD ciphertext at epoch 0 for `seq` — `decrypt_video_frame` must
/// actually succeed, so placeholder bytes cannot be used here.
fn sealed_video_frame(seq: u64, plaintext_len: usize, key: &EncryptionKey) -> Frame {
    let nonce = Nonce::from_seq_and_stream(seq, VIDEO_STREAM_ID);
    let plaintext = vec![0x5A; plaintext_len];
    let ct = encrypt(key, &nonce, VIDEO_AAD, &plaintext).expect("encrypt");
    video_frame(seq, ct)
}

fn env_line() -> String {
    let cpu = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("model name"))
                .map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string())
        })
        .unwrap_or_else(|| "unknown CPU".to_string());
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    format!(
        "{} {} ({cores} cores) | {} | power: {} | loadavg: {}",
        std::env::consts::OS,
        cpu,
        std::env::consts::ARCH,
        power_state(),
        loadavg()
    )
}

/// AC vs battery from sysfs — the dominant run-to-run variable on a
/// laptop-class host. Supply names differ per machine (`AC`, `AC0`); if
/// none is present (desktop box, CI runner), report that honestly rather
/// than guessing.
fn power_state() -> String {
    for name in ["AC", "AC0"] {
        if let Ok(v) = std::fs::read_to_string(format!("/sys/class/power_supply/{name}/online")) {
            return match v.trim() {
                "1" => "AC".to_string(),
                "0" => "battery".to_string(),
                other => format!("unknown ({other})"),
            };
        }
    }
    "unknown (no AC entry)".to_string()
}

/// 1/5/15-minute load averages, straight from `/proc/loadavg` so the run's
/// host load is reproducible from the bench output itself.
fn loadavg() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .ok()
        .map(|s| {
            let parts: Vec<&str> = s.split_whitespace().take(3).collect();
            if parts.len() == 3 {
                parts.join(" ")
            } else {
                "unknown".to_string()
            }
        })
        .unwrap_or_else(|| "unknown".to_string())
}

// ---------------------------------------------------------------------------
// Loopback transports (localhost lower bounds — NOT USB and NOT LAN numbers).
// `origin` is process-wide (same clock across tasks), and `t0` travels in-band
// with the payload, so the measured delta is a true one-way
// write→read-complete without any side channel. Both loops are lockstep
// (1-byte ack paces the sender) so no frame queues behind another. The first
// `LOOPBACK_WARMUP` round trips per stage are untimed — the sync stages warm
// up too, so the loopback rows should not be the only cold-start measurements.
// ---------------------------------------------------------------------------

/// Untimed warmup round trips before each loopback stage's measured loop.
const LOOPBACK_WARMUP: usize = 10;

/// One-way localhost TCP write→read of one wire frame. Shape of the USB path
/// (adb forwards TCP), minus adb and minus the device.
async fn tcp_loopback(wire: &[u8], origin: Instant, iters: usize) -> Vec<f64> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("bind tcp");
    let addr = listener.local_addr().expect("tcp addr");

    let frame_len = wire.len();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.expect("accept");
        let mut rest = vec![0u8; frame_len];
        let mut head = [0u8; 16];
        let mut deltas = Vec::with_capacity(iters);
        for i in 0..(LOOPBACK_WARMUP + iters) {
            sock.read_exact(&mut head).await.expect("read t0");
            let t0_nanos = u128::from_le_bytes(head);
            sock.read_exact(&mut rest).await.expect("read frame");
            if i >= LOOPBACK_WARMUP {
                let t1_nanos = origin.elapsed().as_nanos();
                // nanos → ms (samples are consumed by `stats` as milliseconds)
                deltas.push((t1_nanos.saturating_sub(t0_nanos)) as f64 / 1_000_000.0);
            }
            sock.write_all(&[0xA5]).await.expect("ack");
        }
        deltas
    });

    let mut sock = TcpStream::connect(addr).await.expect("connect");
    let mut msg = vec![0u8; 16 + wire.len()];
    msg[16..].copy_from_slice(wire);
    let mut ack = [0u8; 1];
    for _ in 0..(LOOPBACK_WARMUP + iters) {
        let t0 = origin.elapsed().as_nanos();
        msg[..16].copy_from_slice(&t0.to_le_bytes());
        sock.write_all(&msg).await.expect("write frame");
        sock.read_exact(&mut ack).await.expect("read ack");
    }
    server.await.expect("server task")
}

/// One-way localhost QUIC write→read of one wire frame over a raw quinn
/// endpoint (server → client = device → desktop direction), lockstep paced by
/// a client ack stream. Measures the QUIC stack + loopback floor for the WiFi
/// path — the 20–40 ms budget row is dominated by LAN/WiFi RTT, which a
/// loopback run cannot observe.
async fn quic_loopback(wire: Vec<u8>, origin: Instant, iters: usize) -> Vec<f64> {
    // quinn's SendStream/RecvStream expose inherent write_all/read_exact.

    // Self-signed bench cert; the client trusts it explicitly — no
    // known_hosts file and no product identity state is touched.
    //
    // rustls cannot auto-select a CryptoProvider here: the workspace graph
    // enables both `ring` (quinn) and `aws-lc-rs` (idevice) on rustls, so
    // pick ring explicitly — the same provider the product installs at its
    // seam (transport/quic.rs `make_client_endpoint`). This bench builds its
    // own endpoint and never calls that seam, so it installs it itself.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let certified =
        rcgen::generate_simple_self_signed(vec!["bench.local".to_string()]).expect("rcgen cert");
    let cert_der = certified.cert.der().clone();
    let key_der = certified.key_pair.serialize_der();

    let server_cfg = quinn::ServerConfig::with_single_cert(
        vec![cert_der.clone()],
        rustls::pki_types::PrivateKeyDer::Pkcs8(key_der.into()),
    )
    .expect("server config");
    let server_ep = quinn::Endpoint::server(server_cfg, "127.0.0.1:0".parse().unwrap())
        .expect("bind quic server");
    let server_addr = server_ep.local_addr().expect("quic addr");

    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert_der).expect("add trust anchor");
    let tls = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let client_cfg = quinn::ClientConfig::new(Arc::new(
        quinn::crypto::rustls::QuicClientConfig::try_from(tls).expect("quic client config"),
    ));
    let mut client_ep = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).expect("bind quic");
    client_ep.set_default_client_config(client_cfg);
    let frame_len = wire.len();
    let server = tokio::spawn(async move {
        let incoming = server_ep.accept().await.expect("incoming");
        let conn = incoming.await.expect("quic handshake");
        let mut video = conn.open_uni().await.expect("video stream");
        let mut head = [0u8; 16];
        let mut ack = [0u8; 1];
        let mut acks: Option<quinn::RecvStream> = None;
        // Warmup round trips are written but not timed; the client records.
        for _ in 0..(LOOPBACK_WARMUP + iters) {
            let t0 = origin.elapsed().as_nanos();
            head.copy_from_slice(&t0.to_le_bytes());
            video.write_all(&head).await.expect("write t0");
            video.write_all(&wire).await.expect("write frame");
            // A uni stream only becomes visible to the peer on its first
            // write, so the client's ack stream cannot exist until it has
            // read frame 1 — accept it lazily, never before writing.
            if acks.is_none() {
                acks = Some(conn.accept_uni().await.expect("ack stream"));
            }
            acks.as_mut()
                .expect("ack stream")
                .read_exact(&mut ack)
                .await
                .expect("read ack");
        }
    });

    let conn = client_ep
        .connect(server_addr, "bench.local")
        .expect("start connect")
        .await
        .expect("quic connect");
    let mut video = conn.accept_uni().await.expect("accept video");
    let mut acks = conn.open_uni().await.expect("open ack");
    let mut deltas = Vec::with_capacity(iters);
    let mut head = [0u8; 16];
    let mut rest = vec![0u8; frame_len];
    for i in 0..(LOOPBACK_WARMUP + iters) {
        video.read_exact(&mut head).await.expect("read t0");
        let t0_nanos = u128::from_le_bytes(head);
        video.read_exact(&mut rest).await.expect("read frame");
        if i >= LOOPBACK_WARMUP {
            let t1_nanos = origin.elapsed().as_nanos();
            // nanos → ms (samples are consumed by `stats` as milliseconds)
            deltas.push((t1_nanos.saturating_sub(t0_nanos)) as f64 / 1_000_000.0);
        }
        acks.write_all(&[0xA5]).await.expect("write ack");
    }
    // Flush the final ack (FIN) and stay alive until the server side drops —
    // otherwise the last ack races the connection close and the server's
    // final read fails intermittently.
    acks.finish().expect("finish ack stream");
    conn.closed().await;
    server.await.expect("server task");
    deltas
}

/// One composed receive-path iteration as `VideoReader` runs it (feed →
/// try_decode → decrypt). Returns (total, decode-part, decrypt-part); the
/// parts are captured from the same iterations so the table's cross-check
/// can prove the composed total equals the sum of its own in-run parts.
fn composed_step(
    wire: &[u8],
    key: &EncryptionKey,
    dec: &mut FrameDecoder,
    guard: &mut ReplayGuard,
) -> (Duration, Duration, Duration) {
    guard.reset();
    let t = Instant::now();
    let t0 = Instant::now();
    dec.feed(wire);
    let f = dec.try_decode().expect("decode").expect("frame");
    let decode = t0.elapsed();
    let t1 = Instant::now();
    let out = decrypt_video_frame(&f, key, 0, guard).expect("decrypt");
    let decrypt = t1.elapsed();
    std::hint::black_box(&out);
    (t.elapsed(), decode, decrypt)
}

fn main() {
    let cfg = Config::from_args();
    println!("openmirror-core latency bench — mode={}", cfg.mode);
    println!("environment: {}", env_line());
    println!();
    println!(
        "payload: P-frame ≈ {PFRAME} B, keyframe ≈ {KEYFRAME} B \
         (synthetic H.264 sizes: ~8 Mbps @ 30 fps avg / every-30th keyframe)"
    );
    println!();

    let origin = Instant::now();
    let key = EncryptionKey::from_bytes([7u8; 32]);
    let mut rows: Vec<Row> = Vec::new();

    // --- wire decode (length-prefixed bincode frame → Frame) --------------
    for (stage, size, payload) in [
        ("wire_decode_pframe", PFRAME, "P-frame 32 KiB"),
        ("wire_decode_keyframe", KEYFRAME, "keyframe 256 KiB"),
    ] {
        let frame = sealed_video_frame(1, size, &key);
        let wire = encode_frame(&frame);
        let mut dec = FrameDecoder::new();
        let samples = run_sync(&cfg, || {
            let t = Instant::now();
            dec.feed(&wire);
            let f = dec.try_decode().expect("decode").expect("frame");
            std::hint::black_box(&f);
            t.elapsed()
        });
        rows.push(Row {
            stage,
            payload,
            stats: stats(&samples),
        });
    }

    // --- AEAD decrypt + replay check (transport receive side) -------------
    for (stage, size, payload) in [
        ("video_decrypt_pframe", PFRAME, "P-frame 32 KiB"),
        ("video_decrypt_keyframe", KEYFRAME, "keyframe 256 KiB"),
    ] {
        let frame = sealed_video_frame(1, size, &key);
        let mut guard = ReplayGuard::new();
        let samples = run_sync(&cfg, || {
            // Fresh replay state per sample so the fixed-seq frame replays
            // legally; reset stays outside the timed region (the product
            // resets only on reconnect).
            guard.reset();
            let t = Instant::now();
            let out = decrypt_video_frame(&frame, &key, 0, &mut guard).expect("decrypt");
            std::hint::black_box(&out);
            t.elapsed()
        });
        rows.push(Row {
            stage,
            payload,
            stats: stats(&samples),
        });
    }

    // --- receive path as composed in VideoReader/QuicTransport::read_video_frame
    // Sub-timed (decode part vs decrypt part) so the cross-check printed with
    // the table shows the composed total = sum of its own in-run parts: the
    // composition itself adds no glue (docs/compatibility.md "Latency").
    let mut crosscheck: Vec<(&'static str, f64, f64, f64)> = Vec::new();
    for (stage, size, payload) in [
        ("receive_path_pframe", PFRAME, "P-frame 32 KiB"),
        ("receive_path_keyframe", KEYFRAME, "keyframe 256 KiB"),
    ] {
        let frame = sealed_video_frame(1, size, &key);
        let wire = encode_frame(&frame);
        let mut dec = FrameDecoder::new();
        let mut guard = ReplayGuard::new();
        for _ in 0..cfg.warmup {
            composed_step(&wire, &key, &mut dec, &mut guard);
        }
        let mut totals = Vec::with_capacity(cfg.n);
        let mut decode_parts = Vec::with_capacity(cfg.n);
        let mut decrypt_parts = Vec::with_capacity(cfg.n);
        for _ in 0..cfg.n {
            let (total, decode, decrypt) = composed_step(&wire, &key, &mut dec, &mut guard);
            totals.push(total.as_secs_f64() * 1000.0);
            decode_parts.push(decode.as_secs_f64() * 1000.0);
            decrypt_parts.push(decrypt.as_secs_f64() * 1000.0);
        }
        rows.push(Row {
            stage,
            payload,
            stats: stats(&totals),
        });
        crosscheck.push((
            stage,
            stats(&decode_parts).p50,
            stats(&decrypt_parts).p50,
            stats(&totals).p50,
        ));
    }

    // --- localhost transport lower bounds ---------------------------------
    let frame = sealed_video_frame(1, PFRAME, &key);
    let wire = encode_frame(&frame);

    print!("tcp_loopback … ");
    let samples = tokio::runtime::Runtime::new()
        .expect("tokio runtime")
        .block_on(tcp_loopback(&wire, origin, cfg.io_n));
    println!("{} samples", samples.len());
    rows.push(Row {
        stage: "tcp_loopback_one_way",
        payload: "P-frame 32 KiB on 127.0.0.1",
        stats: stats(&samples),
    });

    print!("quic_loopback … ");
    let samples = tokio::runtime::Runtime::new()
        .expect("tokio runtime")
        .block_on(quic_loopback(wire, origin, cfg.io_n));
    println!("{} samples", samples.len());
    rows.push(Row {
        stage: "quic_loopback_one_way",
        payload: "P-frame 32 KiB on 127.0.0.1",
        stats: stats(&samples),
    });

    // --- the table ---------------------------------------------------------
    println!();
    println!("| Stage (measured) | Payload | n | min (ms) | P50 (ms) | P95 (ms) | max (ms) |");
    println!("|---|---|---:|---:|---:|---:|---:|");
    for r in &rows {
        println!(
            "| {} | {} | {} | {:.3} | {:.3} | {:.3} | {:.3} |",
            r.stage, r.payload, r.stats.n, r.stats.min, r.stats.p50, r.stats.p95, r.stats.max
        );
    }

    // Cross-check: the composed rows' own sub-timers, from the same iterations.
    // parts sum ≈ total ⇒ the composition adds no glue; standalone parts can
    // still read cheaper because an isolated row reuses allocator/page state a
    // 3-buffer concurrent cycle cannot (see docs/compatibility.md).
    println!();
    println!("| Composed cross-check | decode part | decrypt part | parts sum | total |");
    println!("|---|---:|---:|---:|---:|");
    for (stage, decode, decrypt, total) in &crosscheck {
        println!(
            "| {stage} (P50 ms) | {decode:.3} | {decrypt:.3} | {:.3} | {total:.3} |",
            decode + decrypt
        );
    }
}
