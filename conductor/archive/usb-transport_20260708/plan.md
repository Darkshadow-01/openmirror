# USB Transport Implementation Plan

## Track: usb-transport_20260708

## Task Breakdown

### Task 1: UsbTransport core struct
- [x] Create `crates/core/src/transport/usb.rs` with `UsbTransport` struct
- [x] Fields: `reader: FrameDecoder`, `stream: TcpStream`, `session: Option<Session>`
- [x] `connect(serial, port)` → forward port, connect TCP, return `UsbTransport`
- [x] `disconnect()` → drop session, clear state
- [x] Unit tests: session creation

### Task 2: Handshake exchange
- [x] `perform_handshake()` → send Handshake frame, receive Handshake response
- [x] Validate frame_type == Handshake, extract session params
- [x] Return `Session` with session_id, seq counters
- [x] Unit tests: handshake frame encode/decode roundtrip

### Task 3: Frame send/recv
- [x] `send_frame(frame: Frame)` → encode + write to TCP
- [x] `recv_frame() -> Result<Frame>` → read from TCP, decode
- [x] Handle incomplete reads (buffering in FrameDecoder)
- [x] Unit tests: send/recv roundtrip

### Task 4: Video streaming loop
- [x] `stream_video(tx: mpsc::Sender<VideoFrame>)` → read loop for VideoFrame type
- [x] Dispatch Video frames to channel, drop Heartbeat/Control to appropriate handlers
- [x] Configurable: skip non-video frames when only streaming
- [x] Unit tests: frame dispatch logic

### Task 5: Heartbeat keepalive
- [x] `start_heartbeat()` → channel for heartbeat signals
- [x] Track last_recv timestamp, detect timeout
- [x] On timeout → `is_heartbeat_timeout()` returns true
- [x] Unit tests: heartbeat timeout detection

### Task 6: Error recovery
- [x] Map protocol errors to transport errors via TransportError enum
- [x] On IO error → propagate via `?` operator
- [x] Expose `is_connected()` query
- [x] Unit tests: error types

### Task 7: Integration test
- [x] Mock ADB TCP connection with TcpListener
- [x] Test handshake roundtrip with echo server
- [x] Test video frame encoding

## Dependencies Between Tasks
- Task 1 → all others (foundation)
- Task 2 → Task 4, 5, 6 (needs session)
- Task 3 → Task 4, 5 (needs send/recv)
- Task 4, 5, 6 → Task 7 (integration test needs all pieces)

## Testing Strategy
- Each task includes unit tests
- Task 7: integration test with mock transport
- All tests pass: `cargo test -p openmirror-core`

## Estimated Effort
- Tasks 1-3: Core framing (small)
- Tasks 4-6: Streaming logic (medium)
- Task 7: Integration test (small)

## Phase: Review Fixes
- [x] Task: Apply review suggestions — module docs, handshake validation, function docs, control events, test naming
