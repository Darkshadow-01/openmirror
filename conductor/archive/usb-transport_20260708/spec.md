# USB Transport Track Specification

## Objective
Implement a framed USB transport layer that bridges ADB socket connections with the existing protocol frame codec, enabling reliable encrypted video streaming from Android to desktop.

## Acceptance Criteria
- [ ] `UsbTransport` struct wraps ADB socket with frame encode/decode
- [ ] Handshake exchange over USB (key exchange + session setup)
- [ ] Video frame streaming with flow control
- [ ] Heartbeat keepalive mechanism
- [ ] Graceful disconnect and error recovery
- [ ] Unit tests for transport framing logic
- [ ] Integration test with mock ADB connection

## Scope
### In Scope
- Frame-level transport over ADB TCP socket (port-forwarded)
- Session lifecycle: connect → handshake → stream → disconnect
- Flow control via windowing (video frames only)
- Error propagation from protocol layer

### Out of Scope
- WiFi/QUIC transport (separate track)
- Encryption implementation (exists in crypto track)
- Video encoding/decoding (exists in wgpu pipeline)
- Android server changes (Kotlin)

## Technical Approach
- Wrap `TcpStream` from ADB port-forward with `FrameEncoder`/`FrameDecoder`
- Reuse existing `protocol::frame_codec` for wire format
- Add transport-level handshake that triggers crypto handshake
- Video frames sent back-to-back; control/heartbeat multiplexed
- Use tokio mpsc for frame dispatch

## Dependencies
- `crates/core/src/protocol/frame.rs` (FrameType, Frame)
- `crates/core/src/protocol/frame_codec.rs` (encode_frame, decode_frame, FrameDecoder)
- `crates/core/src/transport/adb.rs` (port forwarding)
- `crates/core/src/crypto/` (key exchange, AEAD)

## Risk Assessment
- **Low risk**: Builds on proven ADB socket + frame codec
- **Medium risk**: Flow control tuning for high-framerate video
- **Mitigation**: Start with no flow control, add windowing in follow-up if needed
