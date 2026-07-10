# API Reference

OpenMirror provides a gRPC API for programmatic access to mirroring functionality.

## Server

The gRPC server runs on `localhost:50051` when started in server mode.

### Start Server

```bash
openmirror --server
# or
openmirror server --port 50051
```

## Services

### OpenMirror Service

#### ListDevices

List all connected devices.

```protobuf
rpc ListDevices(ListDevicesRequest) returns (ListDevicesResponse);
```

**Request:** Empty

**Response:**
```protobuf
message ListDevicesResponse {
  repeated Device devices = 1;
}

message Device {
  string serial = 1;
  string model = 2;
  string state = 3;
  DevicePlatform platform = 4;
  TransportType transport = 5;
}
```

#### Connect

Connect to a device and start mirroring.

```protobuf
rpc Connect(ConnectRequest) returns (ConnectResponse);
```

**Request:**
```protobuf
message ConnectRequest {
  string serial = 1;
  TransportType transport = 2;  // TRANSPORT_USB or TRANSPORT_WIFI
}
```

**Response:**
```protobuf
message ConnectResponse {
  bool success = 1;
  string session_id = 2;
  string error = 3;
}
```

#### Disconnect

Disconnect from a device.

```protobuf
rpc Disconnect(DisconnectRequest) returns (DisconnectResponse);
```

**Request:**
```protobuf
message DisconnectRequest {
  string serial = 1;
}
```

**Response:**
```protobuf
message DisconnectResponse {
  bool success = 1;
}
```

#### GetStatus

Get connection status and statistics.

```protobuf
rpc GetStatus(GetStatusRequest) returns (GetStatusResponse);
```

**Request:**
```protobuf
message GetStatusRequest {
  string serial = 1;
}
```

**Response:**
```protobuf
message GetStatusResponse {
  SessionStatus status = 1;
}

message SessionStatus {
  bool connected = 1;
  uint64 bytes_sent = 2;
  uint64 bytes_received = 3;
  uint64 frames_rendered = 4;
  double latency_ms = 5;
}
```

#### StreamFrames

Stream video frames from a device.

```protobuf
rpc StreamFrames(StreamFramesRequest) returns (stream Frame);
```

**Request:**
```protobuf
message StreamFramesRequest {
  string serial = 1;
}
```

**Response:**
```protobuf
message Frame {
  uint32 width = 1;
  uint32 height = 2;
  bytes jpeg = 3;
  uint64 timestamp_us = 4;
}
```

#### SendTouch

Send touch input to a device.

```protobuf
rpc SendTouch(SendTouchRequest) returns (SendTouchResponse);
```

**Request:**
```protobuf
message SendTouchRequest {
  string serial = 1;
  TouchEvent event = 2;
}

message TouchEvent {
  TouchAction action = 1;  // TOUCH_DOWN, TOUCH_MOVE, TOUCH_UP
  float x = 2;
  float y = 3;
}
```

**Response:**
```protobuf
message SendTouchResponse {
  bool success = 1;
}
```

#### SendKey

Send key input to a device.

```protobuf
rpc SendKey(SendKeyRequest) returns (SendKeyResponse);
```

**Request:**
```protobuf
message SendKeyRequest {
  string serial = 1;
  uint32 keycode = 2;
  KeyAction action = 3;  // KEY_DOWN, KEY_UP
}
```

**Response:**
```protobuf
message SendKeyResponse {
  bool success = 1;
}
```

#### SendScroll

Send scroll input to a device.

```protobuf
rpc SendScroll(SendScrollRequest) returns (SendScrollResponse);
```

**Request:**
```protobuf
message SendScrollRequest {
  string serial = 1;
  float hscroll = 2;
  float vscroll = 3;
}
```

**Response:**
```protobuf
message SendScrollResponse {
  bool success = 1;
}
```

#### Screenshot

Capture a screenshot from a device.

```protobuf
rpc Screenshot(ScreenshotRequest) returns (ScreenshotResponse);
```

**Request:**
```protobuf
message ScreenshotRequest {
  string serial = 1;
}
```

**Response:**
```protobuf
message ScreenshotResponse {
  bytes jpeg = 1;
  uint32 width = 2;
  uint32 height = 3;
}
```

## Enums

### DevicePlatform

```protobuf
enum DevicePlatform {
  PLATFORM_UNKNOWN = 0;
  PLATFORM_ANDROID = 1;
  PLATFORM_IOS = 2;
}
```

### TransportType

```protobuf
enum TransportType {
  TRANSPORT_UNKNOWN = 0;
  TRANSPORT_USB = 1;
  TRANSPORT_WIFI = 2;
}
```

### TouchAction

```protobuf
enum TouchAction {
  TOUCH_DOWN = 0;
  TOUCH_MOVE = 1;
  TOUCH_UP = 2;
}
```

### KeyAction

```protobuf
enum KeyAction {
  KEY_DOWN = 0;
  KEY_UP = 1;
}
```

## Client Examples

See the [examples](./examples/) directory for client implementations in:
- [Python](./examples/python-client.py)
- [Node.js](./examples/node-client.js)
