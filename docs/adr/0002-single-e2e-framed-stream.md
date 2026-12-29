# One end-to-end encrypted framed stream for every link

All data between Host and Companion uses one length-prefixed byte-stream protocol with app-layer X25519 + HKDF + ChaCha20-Poly1305 encryption and a monotonic replay guard. The same framing runs over the LAN TCP socket and the USB AOA bulk pipe (or ADB TCP forward as fallback). QUIC/TLS, audio, and separate feature channels were removed; UDP/QUIC is revisited only if measured LAN latency demands it.

## Considered Options

- QUIC/TLS: better lossy-network behavior, but extra dependencies and complexity on Rust, Kotlin, and later Swift.
- Plain ADB-only transport: proven by scrcpy, but requires USB debugging on the phone and does not match the no-setup goal.

## Consequences

Changing the wire format later breaks cross-language compatibility with all apps; treat the crypto vectors and framing as versioned.
