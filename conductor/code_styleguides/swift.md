# Swift Style Guide

---

## 1. Formatting

- Use Swift official formatter (swiftformat).
- Line length: 100 characters max.
- Indentation: 4 spaces.

---

## 2. Naming Conventions

| Item | Convention | Example |
|------|------------|---------|
| Functions | camelCase | `calculateHash()` |
| Variables | camelCase | `sessionKey` |
| Constants | camelCase | `maxFrameSize` |
| Classes | PascalCase | `FrameCodec` |
| Protocols | PascalCase | `Transport` |
| Enums | PascalCase | `ConnectionState` |
| Files | PascalCase | `FrameCodec.swift` |

---

## 3. Code Organization

### File Structure
```swift
// 1. Imports
import Foundation
import Network

// 2. Protocols
protocol FrameEncoder {
    func encode(_ frame: Frame) -> Data?
}

// 3. Classes
class H264Encoder: FrameEncoder {
    // Properties
    // Init
    // Methods
}

// 4. Extensions
extension H264Encoder {
    // Additional methods
}
```

---

## 4. Optionals

### Safe Unwrapping
```swift
// Prefer guard
guard let data = frame.data else {
    return nil
}

// Or optional binding
if let data = frame.data {
    process(data)
}

// Nil coalescing
let length = frame?.data?.count ?? 0
```

### Never
- Force unwrap (`!`)
- Implicitly unwrapped optionals (`Type!`) except `@IBOutlet`

---

## 5. Error Handling

### Do-Catch
```swift
do {
    let encrypted = try encrypt(frame, with: key)
    send(encrypted)
} catch EncryptionError.invalidKey {
    log.error("Invalid encryption key")
} catch {
    log.error("Encryption failed: \(error)")
}
```

### Result Type
```swift
func encrypt(_ frame: Frame, with key: Data) -> Result<Data, Error> {
    // ...
}
```

---

## 6. Concurrency (Swift 5.5+)

### Async/Await
```swift
func captureFrame() async throws -> Frame {
    let sampleBuffer = try await captureSession.nextSampleBuffer()
    return try encode(sampleBuffer)
}

// Usage
Task {
    do {
        let frame = try await captureFrame()
        process(frame)
    } catch {
        handleError(error)
    }
}
```

### Actors
```swift
actor FrameQueue {
    private var queue: [Frame] = []
    
    func enqueue(_ frame: Frame) {
        queue.append(frame)
    }
    
    func dequeue() -> Frame? {
        guard !queue.isEmpty else { return nil }
        return queue.removeFirst()
    }
}
```

---

## 7. Network.framework

### NWConnection
```swift
let connection = NWConnection(
    host: NWEndpoint.Host("127.0.0.1"),
    port: 7200,
    using: .tcp
)

connection.stateUpdateHandler = { state in
    switch state {
    case .ready:
        self.sendInitialHandshake()
    case .failed(let error):
        self.handleConnectionFailure(error)
    default:
        break
    }
}

connection.start(queue: .main)
```

### NWListener
```swift
let listener = try NWListener(using: parameters, on: 7200)
listener.newConnectionHandler = { connection in
    self.handleNewConnection(connection)
}
listener.start(queue: .main)
```

---

## 8. ReplayKit

### Broadcast Extension
```swift
class SampleHandler: RPBroadcastSampleHandler {
    override func processSampleBuffer(_ sampleBuffer: CMSampleBuffer, with stream: RPSampleBufferType) {
        guard stream == .screen else { return }
        
        // Encode frame
        guard let frame = encoder.encode(sampleBuffer) else { return }
        
        // Send to main app via Darwin socket
        sendToMainApp(frame)
    }
}
```

---

## 9. Testing

### Unit Tests
```swift
import XCTest

class FrameCodecTests: XCTestCase {
    func testEncodeDecodeRoundtrip() throws {
        let frame = Frame(data: Data([1, 2, 3]))
        let encoded = try FrameCodec.encode(frame)
        let decoded = try FrameCodec.decode(encoded)
        XCTAssertEqual(frame, decoded)
    }
}
```

### UI Tests
```swift
func testConnectButton() {
    let app = XCUIApplication()
    app.launch()
    
    let connectButton = app.buttons["Connect"]
    XCTAssertTrue(connectButton.exists)
    
    connectButton.tap()
    
    let mirrorView = app.otherElements["MirrorView"]
    XCTAssertTrue(mirrorView.waitForExistence(timeout: 5))
}
```

---

## 10. Documentation

### DocC
```swift
/// Captures screen frames from the device.
///
/// Uses ReplayKit to capture the screen and VideoToolbox
/// to encode frames as H.264.
///
/// - Parameter config: Capture configuration
/// - Returns: Async stream of encoded video frames
func captureScreen(config: CaptureConfig) -> AsyncStream<Frame> {
    // ...
}
```

---

## 11. Security

### Keychain
```swift
func storeKey(_ key: Data, for account: String) throws {
    let query: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrAccount as String: account,
        kSecValueData as String: key,
        kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly
    ]
    
    SecItemAdd(query as CFDictionary, nil)
}
```

### CryptoKit
```swift
import CryptoKit

func encrypt(_ plaintext: Data, using key: SymmetricKey) throws -> Data {
    let sealedBox = try AES.GCM.seal(plaintext, using: key)
    return sealedBox.combined!
}
```

---

## 12. Performance

### Memory
- Use `Autoreleasepool` in tight loops
- Avoid copying large data structures
- Use `Data` with move semantics

### Threading
- Use `@MainActor` for UI updates
- Use `Task.detached` for heavy computations
- Avoid blocking the main thread

---

## 13. App Store Guidelines

### Privacy
- Document all data collection
- Provide privacy policy URL
- Handle App Tracking Transparency

### Permissions
- Request permissions at appropriate times
- Provide clear descriptions for `NSCameraUsageDescription`, etc.
- Handle denial gracefully
