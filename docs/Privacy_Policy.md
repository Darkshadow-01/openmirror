# OpenMirror Privacy Policy

_Last updated: 2026-12-28 (Android USB core plus opt-in LAN runtime)._

## The short version

OpenMirror mirrors and controls your Android device from your computer over USB,
or over your local network when you explicitly opt in to LAN exposure.
Everything that travels between them is end-to-end encrypted, nothing routes
through a server we operate, and the app collects no telemetry, analytics, or
crash reports.

## What travels between devices

- **USB:** Video, audio, control, and clipboard traffic is end-to-end encrypted
  with X25519 + ChaCha20-Poly1305 over the ADB USB forward. The Android server
  listens only on device loopback (`127.0.0.1`); the desktop ADB forward binds
  host loopback. No OpenMirror server or cloud service is in the data path.
- **LAN (opt-in):** The Android LAN listener and mDNS advertisement do not
  start unless the service is explicitly opted in (`enable_lan` extra or a
  pairing URI). When enabled, Android advertises `_openmirror._tcp` with the
  protocol version, platform, a truncated public-key fingerprint, and
  capability names, and accepts QUIC connections on port 7200; all media,
  control, and continuity data inside QUIC uses the same app-layer X25519 +
  ChaCha20-Poly1305 encryption. LAN discovery metadata is visible to peers on
  the same network.
- **Consent gate:** Video and audio are withheld on both sides until trust is
  authorized (SAS comparison/pin match on USB and first-pairing LAN; matching
  pinned identities on reconnect).
- **No telemetry:** No analytics, crash reporting, session recordings, or
  usage data are sent anywhere. Clipboard text, notifications, audio, and
  mirrored video are relayed only to the paired peer and are not persisted.

## What is stored on this computer

| Data | Where | Why / lifetime |
|---|---|---|
| App settings (`app_settings`: theme, scale mode, auto-connect, clipboard/notification/transfer/audio options, bitrate, audio output device) | Local SQLite (`app.db`) | Kept until app data is deleted |
| Saved LAN endpoints (`lan_endpoints`: fingerprint, label, platform, capabilities, host, port, last seen) | Local SQLite (`app.db`) | Discovery metadata only; kept until endpoint removal or app data deletion |
| Paired device registry (`paired_devices`: fingerprint, nickname, platform, timestamps, per-device video prefs; `device_permissions`: capability mask) | Local SQLite (`app.db`) | Metadata only; Forget removes the registry row and permissions, while session history is retained |
| Session history (`session_history`: device id, transport, start/end timestamps, disconnect reason) | Local SQLite (`app.db`) | Metadata only; retained after Forget until app data is deleted |
| Desktop X25519 identity private key | OS keychain/service `openmirror`, account `desktop-identity` | Stable desktop identity; never written to SQLite |
| Pinned LAN peer public keys | OS keychain/service `openmirror`, account `lan-peer-<fingerprint>` | Stable trusted reconnect; never written to SQLite |
| SAS fingerprints, session keys, live clipboard/notification/audio/video data | Memory only | Cleared when the session ends; clipboard and notification content are never written to SQLite |
| WebView window session data | Desktop WebView `sessionStorage` | Remembers the last frame aspect ratio per device serial for the window session; legacy settings in `localStorage` are deleted on startup |
| Diagnostic logs | Console/stdout only | **No log files are written to disk.** |
| Screenshots | Your chosen save location | Yours to manage — the app never re-reads or deletes them |
| Received files | Desktop configured transfer directory (default `<downloads>/OpenMirror`) | Written as a `.part` file, renamed after SHA-256 verification; yours to manage |

`app.db` lives in your OS application-data directory (`~/.local/share/openmirror/app.db`
on Linux). Pre-cleanup legacy tables are dropped on init. No private keys,
session keys, tokens, clipboard text, notification content, audio recordings,
or video recordings are written to SQLite.

## What is stored on your Android device

| Data | Where | Why / lifetime |
|---|---|---|
| Device X25519 identity ciphertext, IV, and generation | App-private SharedPreferences `openmirror_identity` | Wrapped by a non-exportable AndroidKeyStore AES-256-GCM key; the private seed is never stored in plaintext; `allowBackup=false` |
| Trusted desktop public key and feature permission mask | App-private SharedPreferences `openmirror_trusted` (`trusted_desktop_pubkey`, `permissions_mask`) | Public key only; reset when you forget the desktop; `allowBackup=false` |
| Received LAN files | App-private `files/incoming/<validated name>` | Yours to manage |
| Legacy `discovery_seed` | Removed | Migrated once to the wrapped identity and cleared; it is not an identity key |
| Logs | Android logcat only | No persistent log files on the device |

## Deletion

- **Desktop:** Quit OpenMirror and delete the `openmirror` directory in your OS
  application-data directory (`~/.local/share/openmirror` on Linux), including
  `app.db`. To rotate the desktop identity or remove LAN trust pins, delete the
  `openmirror` / `desktop-identity` and `openmirror` / `lan-peer-*` entries
  from your OS keychain. Forget in the paired-devices UI removes the keychain
  pin plus the `paired_devices` and `device_permissions` rows but retains
  `session_history`; delete the app-data directory to clear session history and
  saved endpoints. Delete screenshots and received files from the locations you
  chose.
- **Android:** Clear the app's storage or uninstall OpenMirror. Clearing storage
  removes the stored identity ciphertext and trusted desktop pin; uninstalling
  also removes the AndroidKeyStore wrapping key. Delete received files under
  `files/incoming` if you no longer want them.

## Changes

Material changes to this policy will be recorded in this file with an
updated date.
