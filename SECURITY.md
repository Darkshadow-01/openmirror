# Security Policy

## Supported Versions

| Version | Supported |
|---------|-----------|
| 1.x (future) | ✅ |
| < 1.0 (alpha) | ❌ |

## Reporting a Vulnerability

Report vulnerabilities to **security@openmirror.dev**.

Do not file public issues for security vulnerabilities. We will acknowledge
within 48 hours and provide a timeline for the fix.

## Security Architecture

- **E2E encryption**: ChaCha20-Poly1305 AEAD with X25519 ECDH key exchange
- **No plaintext mode**: Encryption cannot be disabled
- **No cloud dependency**: USB and LAN modes work offline
- **Private keys**: Stored in OS keychain, never in SQLite
- **Auditability**: Full source available; reproducible builds
