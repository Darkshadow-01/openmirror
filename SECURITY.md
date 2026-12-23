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

## Threat Model

The adversary-to-mitigation model for USB, LAN, pairing/SAS, per-OS key
storage, the loopback helper token, file paths, and the planned relay is in
[docs/security-model.md](docs/security-model.md). It records what the current
code enforces and marks planned controls explicitly.

## Security Architecture

- **E2E encryption**: ChaCha20-Poly1305 AEAD with X25519 ECDH key exchange
- **No plaintext mode**: Encryption cannot be disabled
- **No cloud dependency**: USB and LAN modes work offline
- **Private keys**: Stored in OS keychain, never in SQLite
- **Linux key storage caveat**: Requires Secret Service (GNOME Keyring or
  KWallet). While the login keyring is unlocked, other processes running as the
  same user can reach the identity entry; there is no per-app isolation. If
  Secret Service is unavailable, the session fails instead of regenerating the
  identity.
- **Auditability**: Full source available; reproducible builds
