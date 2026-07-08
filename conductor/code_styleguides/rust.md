# Rust Style Guide

---

## 1. Formatting

- Use `rustfmt` with default settings.
- Line length: 100 characters max.
- Run `cargo fmt` before committing.

---

## 2. Naming Conventions

| Item | Convention | Example |
|------|------------|---------|
| Functions | snake_case | `calculate_hash()` |
| Variables | snake_case | `session_key` |
| Constants | SCREAMING_SNAKE | `MAX_FRAME_SIZE` |
| Types | PascalCase | `FrameCodec` |
| Traits | PascalCase | `Transport` |
| Enums | PascalCase | `ConnectionState` |
| Modules | snake_case | `frame_codec` |
| Files | snake_case | `frame_codec.rs` |
| Crates | snake_case | `openmirror-core` |

---

## 3. Code Organization

### Module Structure
```rust
// lib.rs or main.rs
mod crypto;
mod protocol;
mod transport;

// Each module has its own file/directory
```

### Imports
```rust
// Group imports: std, external crates, local
use std::collections::HashMap;

use tokio::io::{AsyncRead, AsyncWrite};
use serde::{Deserialize, Serialize};

use crate::crypto::KeyPair;
use crate::protocol::Frame;
```

---

## 4. Error Handling

### Use `thiserror` for Library Errors
```rust
#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    #[error("key generation failed: {0}")]
    KeyGeneration(String),
    
    #[error("decryption failed: {0}")]
    Decryption(String),
}
```

### Use `anyhow` for Application Errors
```rust
use anyhow::{Context, Result};

fn run() -> Result<()> {
    let config = load_config()
        .context("failed to load configuration")?;
    Ok(())
}
```

### Never
- `unwrap()` in production code
- `expect()` in library code
- `panic!()` in library code

---

## 5. Async Code

### Tokio Patterns
```rust
// Prefer structured concurrency
tokio::select! {
    result = async_operation() => { handle(result) }
    _ = tokio::signal::ctrl_c() => { shutdown() }
}

// Use JoinSet for concurrent tasks
let mut tasks = JoinSet::new();
tasks.spawn(task1());
tasks.spawn(task2());
while let Some(result) = tasks.join_next().await { /* ... */ }
```

### Avoid
- `tokio::spawn` without tracking the JoinHandle
- Long-running blocking tasks in async context (use `spawn_blocking`)
- `#[tokio::main]` in library code

---

## 6. Security Practices

### Crypto
- Use `ring` for all cryptographic operations.
- Never implement custom crypto.
- Zeroize key material: `key.zeroize()`.
- Use `Zeroize` derive macro for key types.

### Secrets
- Never log secrets or session keys.
- Never store private keys in SQLite.
- Use OS keychain for sensitive data.

### Memory
- Use `zeroize` crate for sensitive data.
- Prefer `Vec<u8>` over `String` for key material.

---

## 7. Testing

### Unit Tests
```rust
#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_encrypt_decrypt_roundtrip() {
        let plaintext = b"hello world";
        let key = KeyPair::generate().unwrap();
        let encrypted = encrypt(plaintext, &key).unwrap();
        let decrypted = decrypt(&encrypted, &key).unwrap();
        assert_eq!(plaintext, decrypted.as_slice());
    }
}
```

### Property-Based Tests
```rust
use proptest::prelude::*;

proptest! {
    #[test]
    fn test_aead_roundtrip(
        data in "\\PC{0,1000}",
    ) {
        let key = KeyPair::generate().unwrap();
        let encrypted = encrypt(data.as_bytes(), &key).unwrap();
        let decrypted = decrypt(&encrypted, &key).unwrap();
        prop_assert_eq!(data.as_bytes(), decrypted.as_slice());
    }
}
```

### Test Organization
- One `#[cfg(test)] mod tests` per module.
- Test file: `tests/` directory for integration tests.
- Name tests: `test_<function>_<scenario>`.

---

## 8. Documentation

### Module-Level
```rust
//! Frame codec for the wire protocol.
//! 
//! Handles encoding and decoding of frames with length-prefixed framing.
//! All frames are serialized using bincode for efficiency.
```

### Function-Level
```rust
/// Encrypts a frame using ChaCha20-Poly1305.
///
/// # Arguments
/// * `frame` - The frame to encrypt
/// * `key` - The session encryption key
///
/// # Returns
/// The encrypted frame with authentication tag.
///
/// # Errors
/// Returns `CryptoError::Encryption` if encryption fails.
pub fn encrypt_frame(frame: &Frame, key: &[u8]) -> Result<Vec<u8>, CryptoError> {
    // ...
}
```

---

## 9. Linting

### Clippy Configuration
```toml
[workspace.lints]
rust.unsafe_code = "deny"
clippy.all = "warn"
```

### Key Clippy Lints
- `clippy::all` - Enable all clippy lints
- `clippy::pedantic` - Extra strict lints
- `clippy::nursery` - Experimental lints (use carefully)

---

## 10. Performance

### Principles
- Profile before optimizing.
- Prefer iterators over manual loops.
- Use `Cow<str>` to avoid unnecessary allocations.
- Cache expensive computations.

### Benchmarks
```rust
#[bench]
fn bench_encrypt_frame(b: &mut Bencher) {
    let frame = Frame::test_frame();
    let key = generate_key();
    b.iter(|| encrypt_frame(&frame, &key).unwrap());
}
```

---

## 11. Workspace Best Practices

### Workspace Dependencies
```toml
[workspace.dependencies]
tokio = { version = "1.38", features = ["full"] }
serde = { version = "1.0", features = ["derive"] }
```

### Feature Flags
```toml
[features]
default = []
test-utils = []
```

### Profiles
```toml
[profile.release]
lto = "fat"
codegen-units = 1
panic = "abort"
strip = true
```
