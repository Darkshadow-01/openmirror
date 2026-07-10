# Performance Dashboard

OpenMirror tracks key performance metrics to ensure smooth mirroring experience.

## Latency Targets

| Transport | P50 | P95 | P99 |
|-----------|-----|-----|-----|
| USB | ≤15ms | ≤25ms | ≤40ms |
| WiFi | ≤55ms | ≤85ms | ≤120ms |

## Pipeline Stages

### USB Pipeline
1. **Capture**: 1-2ms (Android Surface → MediaCodec)
2. **Encode**: 2-3ms (H.264 hardware encoding)
3. **Transport**: 1-2ms (USB bulk transfer)
4. **Decrypt**: <1ms (ChaCha20-Poly1305)
5. **Decode**: 2-3ms (FFmpeg/Videotoolbox)
6. **Render**: 1-2ms (wgpu)

### WiFi Pipeline
1. **Capture**: 1-2ms (Android Surface → MediaCodec)
2. **Encode**: 2-3ms (H.264 hardware encoding)
3. **Transport**: 10-30ms (QUIC over WiFi)
4. **Decrypt**: <1ms (ChaCha20-Poly1305)
5. **Decode**: 2-3ms (FFmpeg/Videotoolbox)
6. **Render**: 1-2ms (wgpu)

## Memory Usage

- **Desktop App**: ~150MB RSS
- **Android Server**: ~50MB RSS
- **iOS Companion**: ~40MB RSS

## CPU Usage

- **Idle**: <1% CPU
- **Mirroring**: 5-15% CPU (depending on resolution/framerate)
- **Audio Playback**: <2% CPU

## Network Bandwidth

| Resolution | Framerate | Bitrate |
|------------|-----------|---------|
| 1080p | 30fps | 8-12 Mbps |
| 1080p | 60fps | 15-20 Mbps |
| 720p | 30fps | 4-6 Mbps |
| 720p | 60fps | 8-12 Mbps |

## Profiling

### Enable Profiling

```bash
RUST_LOG=openmirror=debug openmirror
```

### View Metrics

The desktop app displays real-time metrics in the status bar:
- **Latency**: End-to-end frame latency
- **FPS**: Current frames per second
- **Bandwidth**: Current data transfer rate
- **Queue**: Frame queue depth

### Benchmark Suite

Run the automated benchmark suite:

```bash
cd crates/core
cargo bench
```

This generates a report in `target/criterion/` with latency distributions.
