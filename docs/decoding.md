# Host video decoding

The Host decodes H.264 behind the `VideoDecoder` seam in
`crates/desktop/src/video.rs`. Hardware is preferred and the pure-Rust
`rusty_h264` decoder is always available as the fallback.

## Backend selection

| Platform | Hardware backend | Software fallback |
| --- | --- | --- |
| Linux | VA-API via `kodecs-vaapi` (libva loaded at runtime; probes a DRM render node for an H.264 decode entrypoint; NV12 output converted to RGBA) | `rusty_h264` |
| Windows | Media Foundation H.264 decoder MFT via `kessel-video`, hardware-only (`HardwareOnly`) | `rusty_h264` |
| macOS | VideoToolbox H.264 decode via `kessel-video`, hardware-only (`HardwareOnly`, verified when the session opens on the first SPS/PPS) | `rusty_h264` |

`HostSession::new` probes and selects the platform backend once and logs one
line to stderr: either `video decoder: <backend> hardware H.264 selected` or
`video decoder: software (rusty_h264); <backend> hardware unavailable: <reason>`.
The Host never silently claims hardware: the Windows/macOS wrappers refuse
software OS sessions, and any failed hardware probe, configure, or decode logs
a fallback line and switches permanently to `rusty_h264` for the session.

## Fallback behavior

- Probe/init failure at session start selects software immediately.
- A Config packet (SPS/PPS) that the hardware decoder rejects falls back to
  software, which configures from the same packet.
- A hardware decode error or timeout (500 ms) falls back to software, replays
  the cached SPS/PPS into it, and retries the pending access unit. Linux VA-API runs
  `submit`/`receive` on a dedicated worker thread and the Host waits at most 500 ms per
  operation; on deadline expiry it returns an error so the fallback runs. Because synchronous
  libva calls cannot be cancelled, a hung driver call is abandoned on that worker (at most one
  leaked worker per timed-out hardware decoder, after which the session stays on software).
- Hardware decoders receive the cached SPS/PPS prepended to keyframes where
  their OS API expects in-band parameter sets.
- Reference-safe ordered decoding decodes each packet in arrival order as it
  arrives and retains one current frame, with no pending-frame overwrite or
  unbounded queue. Software decode handles any remaining stream the hardware
  refuses. Disconnect clears the frame/decoder. After a Config,
  geometry/rotation change, sequence loss, malformed packet, or delta decode
  failure the pipeline clears stale state and ignores/counts delta frames until
  a fresh IDR keyframe, requesting that keyframe through `VideoFeedback`
  pressure; a failed keyframe decode keeps the last good frame and re-arms that
  wait.

## Status and limitations

- Linux: compile- and unit-tested here, including real VA-API probing and a
  controllable worker-deadline timeout test. The development host's radeonsi driver exposes no
  H.264 decode profile, so the runtime path exercised here logs a fallback to `rusty_h264`;
  actual VA-API H.264 pixel decode and a real driver hang were not run on this host. VA-API
  output requires even NV12 dimensions; odd sizes fall back to software.
- Windows: Media Foundation path uses `kessel-video`'s hardware-only H.264
  decoder. The platform wrapper was cross-target type-checked in isolation
  against `x86_64-pc-windows-msvc`, not run on Windows hardware here (a full
  desktop cross-build needs a Windows C toolchain for `ring`).
- macOS: VideoToolbox path uses `kessel-video`'s hardware-only H.264 decoder.
  The platform wrapper was cross-target type-checked in isolation against
  `x86_64-apple-darwin`, not run on macOS hardware here (same `ring` C build
  limitation for a full desktop cross-build).
- Performance: software YUV→RGBA conversion shares each chroma sample across its 2x2 luma block,
  and the software decoder recycles YUV planes through `rusty_h264::Decoder::recycle_frame`.
  Measured release cost on the development host (AMD Ryzen 5 3550H, 720x1600, median of 5 runs,
  with the command in `README.md`): 8.55 ms/frame software decode + conversion (raw decode
  3.36 ms/frame; conversion 3.91 ms/frame). This is a Host-side stage measurement, not
  glass-to-glass latency; physical hardware latency remains unmeasured as recorded in `README.md`.
- Pacing stays bounded: one decoded frame is retained per Host pipeline with ordered decode, no
  extra queue, and the Companion keeps only one pending frame/Config/waiting keyframe and uses
  MediaCodec CBR when advertised with realtime priority 0. No wire-format change; the Companion
  still sends Annex-B H.264 Config and Frame packets. The Host workspace stays free of `unsafe`.
