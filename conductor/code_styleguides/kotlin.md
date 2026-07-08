# Kotlin Style Guide

---

## 1. Formatting

- Use Kotlin official formatter (ktlint).
- Line length: 100 characters max.
- Indentation: 4 spaces.

---

## 2. Naming Conventions

| Item | Convention | Example |
|------|------------|---------|
| Functions | camelCase | `calculateHash()` |
| Variables | camelCase | `sessionKey` |
| Constants | SCREAMING_SNAKE | `MAX_FRAME_SIZE` |
| Classes | PascalCase | `FrameCodec` |
| Interfaces | PascalCase | `Transport` |
| Enums | PascalCase | `ConnectionState` |
| Packages | lowercase | `com.openmirror.server` |
| Files | PascalCase | `FrameCodec.kt` |

---

## 3. Code Organization

### Package Structure
```
com.openmirror.server/
├── MirrorService.kt
├── SocketServer.kt
├── ScreenCapture.kt
├── FrameFramer.kt
├── H264Encoder.kt
└── PermissionActivity.kt
```

### Imports
```kotlin
// Group imports: stdlib, third-party, project
import android.os.Bundle
import android.app.Activity

import kotlin.concurrent.thread

import com.openmirror.server.MirrorService
```

---

## 4. Null Safety

### Use Safe Calls
```kotlin
val length = frame?.header?.length ?: 0
```

### Use Let for Null Checks
```kotlin
frame?.let {
    processFrame(it)
}
```

### Never
- `!!` operator (force unwrap)
- `as` unsafe cast (use `as?` safe cast)

---

## 5. Coroutines

### Structured Concurrency
```kotlin
lifecycleScope.launch {
    val frames = withContext(Dispatchers.IO) {
        captureFrames()
    }
    renderFrames(frames)
}
```

### Avoid
- GlobalScope.launch
- Unstructured coroutines
- Blocking calls in UI thread

---

## 6. Android Best Practices

### MediaCodec
```kotlin
val codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
codec.start()

// Use callback for async mode
codec.setCallback(object : MediaCodec.Callback() {
    override fun onInputBufferAvailable(codec: MediaCodec, index: Int) {
        // Fill input buffer
    }
    override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
        // Process output buffer
    }
})
```

### InputManager (Reflection)
```kotlin
// Only use reflection for hidden APIs
val inputManager = InputManager::class.java
val injectInputEvent = inputManager.getMethod(
    "injectInputEvent",
    InputEvent::class.java,
    Int::class.javaPrimitiveType
)
```

---

## 7. Testing

### Unit Tests
```kotlin
class FrameCodecTest {
    @Test
    fun `encode decode roundtrip`() {
        val frame = Frame(videoData = byteArrayOf(1, 2, 3))
        val encoded = FrameCodec.encode(frame)
        val decoded = FrameCodec.decode(encoded)
        assertEquals(frame, decoded)
    }
}
```

### Android Tests
```kotlin
@RunWith(AndroidJUnit4::class)
class ScreenCaptureTest {
    @Test
    fun captureFrame() {
        val capture = ScreenCapture(context)
        val frame = capture.captureFrame()
        assertNotNull(frame)
    }
}
```

---

## 8. Documentation

### KDoc
```kotlin
/**
 * Captures screen frames from the device.
 *
 * Uses MediaProjection API to capture the screen and
 * MediaCodec to encode frames as H.264.
 *
 * @param context Android context
 * @param config Capture configuration
 * @return Flow of encoded video frames
 */
fun captureScreen(context: Context, config: CaptureConfig): Flow<Frame> {
    // ...
}
```

---

## 9. Security

### Reflection
- Minimize reflection usage.
- Document why reflection is needed.
- Handle API level changes gracefully.

### Permissions
- Request permissions at runtime.
- Handle permission denial gracefully.
- Never assume permissions are granted.

---

## 10. Performance

### Memory
- Avoid allocations in hot paths.
- Use `ByteBuffer` pooling for frame data.
- Release MediaCodec resources properly.

### Threading
- Use `Dispatchers.IO` for I/O operations.
- Use `Dispatchers.Default` for CPU-bound work.
- Use `Dispatchers.Main` for UI operations.

---

## 11. Build Configuration

### Gradle Kotlin DSL
```kotlin
android {
    compileSdk = 34
    
    defaultConfig {
        minSdk = 21
        targetSdk = 34
    }
    
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    
    kotlinOptions {
        jvmTarget = "1.8"
    }
}
```
