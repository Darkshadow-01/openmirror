# OpenMirror security model

Status: describes the **current tree** (Android-over-USB core plus the Phase 2
LAN runtime). iOS and the WAN relay are not implemented; every statement about
them is marked **Planned**. Terminology matches the protocol specification
([PHASE_2_LAN_PROTOCOL.md](PHASE_2_LAN_PROTOCOL.md)) and TRD §2.7: **TOFU**,
**SAS**, **first pairing**, **trusted reconnect**, **discovery fingerprint**,
**capability negotiation**, and the device **loopback helper token**.

## 1. Adversary-to-mitigation summary

| Trust boundary | Assumed adversary capability | Mitigation in current code | Status |
|---|---|---|---|
| **Host / ADB (USB)** | Another local process without ADB access, or a fake device process on the forwarded port. A host with authorized USB debugging can run shell as the device's shell UID and is outside this boundary. | ADB forward binds `127.0.0.1:7100` to device port `7100` (`crates/core/src/transport/adb.rs`), and Android's `SocketServer` binds `InetAddress.getLoopbackAddress()` (`android-server/.../SocketServer.kt`). The session still performs the X25519 handshake; loopback exposure does not grant control. | Implemented |
| **Default network exposure** | Any process on the LAN or local host discovering or connecting to the device without opt-in. | The USB socket binds loopback only. The LAN QUIC listener (port 7200) and mDNS advertisement start only when `MirrorService` receives an explicit `enable_lan` extra or pairing URI (`lanExposureEnabled`); without opt-in no non-loopback listener or mDNS record exists. | Implemented |
| **Wireless ADB bootstrap (Android 11+)** | On-path LAN attacker, or another local process racing/observing the desktop's `adb` CLI. | Pairing code is validated locally (6 ASCII digits) and never logged or persisted; host and ports are validated before invoking `adb` (no shell, no flag injection). Pairing/connect failures leave no OpenMirror trust state and clear a half-connected endpoint (`adb disconnect`). Pairing trust is device-side ADB; the app session still uses the X25519/SAS/AEAD transport below. ADB's own control channel is unencrypted (same as USB ADB). | Implemented |
| **USB session** | Process able to connect to the forwarded loopback port, or a fake device on that port. | X25519 ECDH → HKDF-SHA256 directional keys → ChaCha20-Poly1305 AEAD; 6-word SAS shown on both sides. Desktop withholds USB video/audio until the user confirms SAS (`SessionState::sas_verified_for`, first accepted frame must be a keyframe) and refuses to send input until confirmed (`commands/input.rs::require_sas_verified`). Android withholds USB video/audio and control until the desktop key matches its TOFU pin or the user confirms on-device (`SocketServer.kt::localAllows` / `controlAuthorized`, `DesktopTrust.kt`); keyframes are requested only after trust. No plaintext mode exists. | Implemented |
| **LAN discovery (mDNS)** | Anyone on the same LAN can send spoofed `_openmirror._tcp.local` records or observe device presence when LAN exposure is opted in. | mDNS is advertised only after explicit LAN opt-in (no advertisement by default). TXT parsing is bounded and validated (`crates/core/src/discovery`); the `fp` TXT record is derived from the device's stable public key but is treated as a discovery hint only and never authenticates. | Implemented |
| **LAN session** | On-path LAN attacker can complete the QUIC/TLS handshake (the self-signed certificate is not validated — `AcceptAnyCertificate` in `transport/quic/mod.rs`) and relay traffic, or a second peer races to replace the active session. | TLS protects the wire; peer identity is the app-layer X25519 handshake with the same USB HKDF, SAS, and ChaCha20-Poly1305. First pairing keeps all data channels and media locked until the desktop confirms SAS (`confirm_sas`) and the Android user trusts the desktop; trusted reconnect requires matching pinned keys. A key mismatch against a pin fails closed (`verify_peer_identity`, `PeerKeyMismatch`); per-(epoch, stream) monotonic sequence guard rejects duplicates/out-of-order (`protocol/replay_guard.rs`). Android's `QuicLanServer` allows one active LAN session: a second connection is closed and its streams aborted without displacing the active session (`claimActiveSession`). | Implemented; Android LAN video sender (#80), desktop LAN video receive/render (#81), Android LAN control receive/dispatch (#82), and desktop LAN input send (#83) are gated by TOFU/SAS, capability negotiation, epoch 0, and replay; strict `QuicVideoFrame` bounds apply before render; hardware cross-language verification remains pending (see protocol spec status) |
| **Per-device feature permissions** | A paired but compromised/buggy peer sending a feature the user disabled, or a revoked/forgotten device attempting to keep a permission. | Sensitive capabilities (clipboard, notifications, file transfer, audio) default off; safe defaults are screen + control. Desktop stores a capability mask per paired-device fingerprint in SQLite `device_permissions`; Android stores the mask in app-private SharedPreferences beside its single pinned desktop. Receiving peers reject disabled capabilities regardless of what the peer advertises or sends: capability negotiation masks local advertisements, and every inbound/outbound runtime path re-checks the live switch (LAN desktop/Android and Android USB). Forgetting a device deletes the permission row and resets the mask; replacing the Android desktop pin resets switches; unknown bits fail closed to safe defaults. Untrusted Android USB/LAN peers see only the safe default capability advertisement until the desktop pin is confirmed. | Implemented (#92). Known limitation: desktop USB has no stable device-to-paired-device fingerprint mapping, so USB sessions use the safe default mask; Android has one pinned desktop (no multi-device Android UI). |
| **Pairing / SAS** | Active MITM presenting its own key, or a user who skips the SAS comparison. | SAS = first 6 bytes of `SHA-256(sorted(local_pub ‖ peer_pub))` mapped to 6 words (48 bits, `crypto/fingerprint.rs`, `crypto/sas.rs`). Android writes its desktop pin only after an explicit on-device notification action gated by the signature permission `com.openmirror.server.permission.TRUST`; the desktop refuses to overwrite a mismatched pin (`PeerKeyMismatch`), while Android replaces its single pin only on an explicit on-device trust action. Android's stable device identity lets desktop pins survive reconnect/restart; rotation is explicit and invalidates existing pins until re-pairing. Optional QR pairing (`discovery/qr_pairing.rs`) encodes the desktop identity plus a single-use 128-bit secret and expiry; the device proves possession with HMAC-SHA256 bound to both identities, default/max TTL 120 s/600 s, max 5 failed attempts, pairing mode exits on success/expiry/overflow, and pairing frames are rejected outside pairing mode. | Implemented (SAS, TOFU pins, QR pairing); user-facing trust revocation remains **Planned** (PRD F3.10) |
| **Desktop identity / key storage** | Disk thief or another OS user reading stored keys; same-user malware; missing keychain backend. | 32-byte X25519 private key stored in the OS keychain via `keyring` 3 (`crypto/keystore.rs`, service `openmirror`, account `desktop-identity`), never in SQLite. `Cargo.toml` enables only native stores (no mock fallback); a test asserts the native store is used. If the store is unavailable, session connect fails instead of generating a throwaway identity. Rust key types zero on drop (`zeroize`). | Implemented; Linux caveat in §4 |
| **Android identity / trust storage** | Another app on the device, or offline access to app storage. | App-private `MODE_PRIVATE` SharedPreferences with `allowBackup="false"`: desktop TOFU pin and permission mask (`openmirror_trusted`) and stable device identity ciphertext (`openmirror_identity`). The X25519 seed is generated once, wrapped by a non-exportable AndroidKeyStore AES-256-GCM key (`openmirror_device_identity_wrap`), and used for both USB and LAN handshakes; the discovery fingerprint is derived from its public key. A stored-but-unreadable identity fails closed (`RotationRequired`) instead of silently regenerating. Legacy `discovery_seed` is migrated once and cleared. | Implemented; limitations in §4 |
| **Loopback helper (injector)** | Another app on the device connecting to loopback, or racing the app's helper connection. | Shell-UID helper binds `127.0.0.1:7101` only; requires a fresh 32-byte (256-bit) random token per deploy generated with `OsRng`, compared in constant time (`MessageDigest.isEqual`) with a 2 s auth timeout (`InjectorMain.kt`, `InjectorProtocol.kt`). The app forwards only already-decrypted, TOFU-authorized control commands on USB or authorized LAN channel 3 (`InjectorBridge.kt`); the helper validates key modifiers/characters and caps inbound text at 4,096 UTF-8 bytes before allocation and never logs text content; the desktop redacts the token from launch output (`adb.rs::launch_app_process`). Optional physical HID mode (`#104`) creates `/dev/uhid` keyboard/mouse devices only after token authentication and an authorized trusted `InputMode(Uhid)` command; `InputMode(Injected)`, helper socket loss, and USB/LAN trusted-session loss destroy them with `UHID_DESTROY`, failures roll back to injected input, and HID reports are never logged. Stale helpers are killed before deploy and on session stop. | Implemented (hardware verification pending) |
| **Files and paths** | Malicious peer choosing file names or content; path traversal; truncated/tampered transfer. | File names are validated on both sides (`protocol/continuity.rs::validate_file_name`, `FileTransfer.kt`): ≤255 bytes, no `/`, `\`, or control characters, not `.`/`..`. Desktop receives into a configured directory or `<downloads>/OpenMirror`, writes `<name>.part`, verifies whole-file SHA-256, and only then renames; a mismatch deletes the `.part` (`transport/file_transfer.rs`, `commands/continuity/transfers.rs`). Android writes app-private `filesDir/incoming`. Single transfer cap 16 GiB, chunk cap 256 KiB. | Implemented |
| **WAN relay** | Relay operator, network attacker, or account attacker. | No relay code exists in this tree. Planned design: relay forwards ciphertext only, so E2E encryption is unaffected; users authenticate with email/password (Argon2id/bcrypt), receive an Ed25519-signed JWT (24 h TTL), and the relay rate-limits 10 connection attempts/min per IP (TRD §2.7). | **Planned** (Year 2) |
| **Local data at rest** | Offline access to the desktop filesystem. | `app.db` stores `app_settings`, `lan_endpoints`, `paired_devices`, `session_history`, and per-device `device_permissions` metadata (no private/session keys, tokens, or clipboard/notification content). Session history is retained after forgetting a device until app data is deleted. SQLCipher at-rest encryption is **Planned**, not implemented. Screenshots and received files are saved where the user chooses. | Implemented (plaintext SQLite); SQLCipher **Planned** |

## 2. Session encryption (USB and LAN)

- **Handshake:** both peers send raw 32-byte X25519 public keys from a
  persistent identity: the desktop loads its private key from the OS keychain,
  and Android uses a stable seed wrapped by AndroidKeyStore (§3, §4)
  (`crates/core/src/transport/encrypted_stream.rs`,
  `crates/core/src/transport/quic/handshake.rs`,
  `android-server/.../DeviceIdentity.kt`). Android's discovery fingerprint is
  the truncated SHA-256 of its X25519 public key, matching desktop
  `discovery_fingerprint`. A trusted reconnect pin therefore survives APK
  restart; rotation is explicit.
- **Key derivation:** `HKDF-SHA256`, salt `openmirror-v1`, info
  `openmirror-v1-d2s-enc` (desktop→device) and `openmirror-v1-s2d-enc`
  (device→desktop); epoch `N > 0` appends `-e{N}` (`crypto/kdf.rs`).
- **AEAD:** ChaCha20-Poly1305 (`ring`). Nonces are 12 bytes built from
  epoch/sequence/stream; AAD is `openmirror-video` or `openmirror-control`.
  There is no plaintext mode and no option to disable encryption.
- **Replay protection:** a monotonic per-`(epoch, stream)` sequence guard runs
  before AEAD decryption; duplicates and out-of-order frames are rejected.
- **Rekey:** the desktop initiates a new epoch at `10_000_000` frames. Rekey
  derives new keys from the same ECDH secret, so it bounds nonce reuse but does
  not provide post-compromise security.
- **QUIC note:** the LAN transport runs inside QUIC TLS with ALPN
  `openmirror/2`, but the TLS certificate is self-signed and accepted without
  validation. The X25519/SAS layer is the actual peer authentication. This is
  deliberate (matching the Android `kwik` runtime) and is why SAS confirmation
  matters on first pairing.

## 3. Pairing, SAS, and trust

- **First pairing (LAN):** data channels and media stay closed until the
  desktop user confirms SAS (`verify_fingerprint` → `confirm_sas`) and the
  Android user trusts the desktop via the on-device notification action;
  rejecting pins nothing. Video and audio are withheld on both sides until
  authorization.
- **Trusted reconnect (LAN):** the desktop pins the peer key in the OS keychain
  (`lan-peer-<fingerprint>`) and passes it as `expected_peer`. A matching key
  skips the prompt; a different key is a hard error and never overwrites the
  pin. The Android side pins the desktop key and only enables media/control
  when the presented key matches. Because both identities are stable, trusted
  reconnect works across restarts; an explicit Android identity rotation makes
  the desktop pin fail closed until re-pairing.
- **USB:** the desktop requires local SAS confirmation each session
  (`sas_verified` is in-memory and reset on connect), and drops USB video/audio
  until confirmed (`SessionState::sas_verified_for`; first accepted frame must
  be a keyframe). Android auto-authorizes a previously pinned desktop key for
  media/control; first pairing with an unknown desktop withholds USB video and
  audio (`SocketServer.localAllows`) until the on-device trust action or pin
  match, and keyframes are requested only after trust. No media leaves Android
  before authorization on either transport.
- **Android device identity:** a 32-byte X25519 seed is generated once, wrapped
  by a non-exportable AndroidKeyStore AES-256-GCM key, and stored as IV,
  ciphertext, and generation in app-private `openmirror_identity`; USB and LAN
  share it. The advertised discovery `fp` is derived from its public key. A
  stored-but-unreadable key fails closed with `RotationRequired` instead of
  silently generating a new identity; `DeviceIdentity.rotate()` performs an
  explicit rotation, bumps the generation, and invalidates existing desktop
  pins until re-pairing. Legacy `discovery_seed` is migrated once and cleared.
- **Session replacement (LAN):** `QuicLanServer` allows one active LAN session.
  A second connection is closed and its streams aborted without displacing or
  closing the active session; the slot clears when the active peer disconnects
  or its handshake stream exits.
- **Revocation:** `forget_paired_device` removes the OS-keychain pin first, then
  the `paired_devices` and `device_permissions` rows (keeping local session
  history); Settings → Devices exposes this behind a confirmation dialog.
  Android `DesktopTrust.forget()` clears the pinned desktop and resets its
  permission mask. Android has no separate device UI for switching or revoking
  trust yet; on-device trust confirmation remains the SAS/QR flow.
- **QR pairing:** the desktop generates `openmirror://pair?v=1&host=…&port=…&pk=…&secret=…&exp=…`
  (`create_lan_pairing_qr`) with a fresh 128-bit secret and a bounded TTL
  (default 120 s, max 600 s). The device parses it strictly, sends
  `FRAME_TYPE_PAIRING_PROOF` (`0x11`, payload `[1B version=1][32B HMAC-SHA256]`)
  over stream 0 during the handshake, and unlocks both sides only after the
  desktop verifies the HMAC and replies `FRAME_TYPE_PAIRING_ACK` (`0x12`,
  `[1B version=1]`). The HMAC message is
  `"openmirror-qr-pair-v1" || desktop_pub || device_pub || exp_le_u64`, so the
  proof is bound to both X25519 identities and expiry. Successful pairing is
  single-use, pins the desktop's peer key and the device's desktop pin, and
  exits pairing mode; expiry and 5 failed attempts also exit pairing mode.
  Pairing frames outside pairing mode are protocol errors. The offer binds the
  desktop identity; the device proves possession of its persistent identity
  key in the HMAC, and both keys are pinned on success. SAS/TOFU remains the
  fallback when no QR pairing mode is active.

## 4. Key and identity storage per OS

| Platform | Store | Entry | At-rest protection | Caveat |
|---|---|---|---|---|
| macOS | Keychain (`keyring` `apple-native`) | service `openmirror`, account `desktop-identity` | OS-encrypted login keychain; access controlled by keychain ACL (unsigned/ad-hoc builds may prompt) | Malware running as the same logged-in user can use the unlocked keychain |
| Windows | Credential Manager (`windows-native`) | same | DPAPI per-user encryption | Malware running as the same user can read the credential |
| Linux | Secret Service (`sync-secret-service`; GNOME Keyring or KWallet) | same | Login keyring encrypted at rest with the login password | See caveat below |
| Android | App-private SharedPreferences (`MODE_PRIVATE`, `allowBackup=false`) + AndroidKeyStore wrapping key (`openmirror_device_identity_wrap`) | `openmirror_trusted` / `trusted_desktop_pubkey`, `permissions_mask`; `openmirror_identity` / `identity_wrapped`, `identity_iv`, `identity_generation` | Device seed is AES-256-GCM ciphertext under a non-exportable AndroidKeyStore key (hardware-backed where supported); private seed never in plaintext prefs | Root or full app-data access can read/alter trust prefs and ciphertext; while the app process is running it can use the Keystore key; Android key material is not explicitly zeroized (JVM GC) |
| iOS | None | — | — | **Planned**; iOS is read-only/not buildable in this tree |

### Linux key-storage caveat

On Linux the desktop identity and LAN peer pins live in the user's Secret
Service login keyring. The login keyring is normally unlocked automatically at
login, and while it is unlocked **any process running as the same user can
reach the `openmirror` entries over D-Bus** — OpenMirror adds no per-app
isolation and no hardware binding (TPM/Secure Enclave). Disk theft is covered by
the keyring's at-rest encryption; same-user malware is not.

If no Secret Service provider is available (headless session, SSH-only session,
or a desktop without GNOME Keyring/KWallet), the keyring call fails and the
connection is refused with `OS keychain unavailable; cannot load desktop
identity` (or the keychain error from `KeychainPeerPins`). OpenMirror fails
closed rather than silently regenerating the TOFU identity. On Linux, the
`keyring` crate is built with `crypto-rust`; that encrypts the D-Bus session with
the Secret Service daemon, not the stored item against same-user processes.

The desktop private key is base64-encoded inside the keychain item. SQLite
(`app.db`) never stores private keys or tokens.

## 5. Loopback helper token boundary

On stock Android, `INJECT_EVENTS` is signature-level, so the sideloaded app
cannot inject input itself. The desktop launches a shell-UID helper over ADB:

```text
app_process / com.openmirror.server.InjectorMain 7101 <64-hex-char-token>
```

- The token is 32 random bytes from `OsRng`, generated fresh per
  `deploy_and_launch` (`crates/core/src/transport/adb.rs`).
- `InjectorMain` binds `127.0.0.1:7101` only, reads the 32-byte token with a 2 s
  timeout, compares it in constant time, and closes the socket on mismatch. It
  stays listening across app reconnects; stale helpers are killed on the next
  deploy and when the session stops.
- Optional physical HID mode (`/dev/uhid`, `#104`) uses the same helper token
  and SAS/TOFU-gated control forwarding: no HID device is created or accepts
  input until an authorized trusted session sends `InputMode(Uhid)`. Choosing
  "Use injected input" destroys both devices; helper disconnect and USB/LAN
  trusted-session loss also reset/destroy them. When `/dev/uhid` is absent or
  device creation fails, the helper stays on injected input and logs only the
  unsupported path (never HID report contents). Physical HID mode does not add
  any cloud dependency or weaken the E2E control path; touch, scroll, device
  controls, and Unicode `Text` remain injected. Hardware verification of OEM
  kernel `/dev/uhid` availability and game/app acceptance remains required.
- The app receives the same port/token through `PermissionActivity` extras and
  connects via `InjectorBridge`; only already-decrypted control commands that
  passed the E2E handshake, TOFU pin check, and replay/AEAD gate are forwarded.
  No video, session keys, or SAS material cross this socket.
- The token is redacted from desktop launch diagnostics; Android logs do not
  contain the token or control payloads.

Residual risks: the token is visible to anything with ADB shell access or root
on the device (which already exceeds this boundary). `PermissionActivity` is an
exported launcher activity, so another app can start it with bogus
`injector_port`/`injector_token` extras; that can break the app's own helper
authentication (denial of service) but cannot disclose the real token or start a
shell-UID helper.

## 6. File paths and names

| Side | Location | Notes |
|---|---|---|
| Desktop incoming | configured transfer directory, else `<downloads>/OpenMirror`; test/bridge mode uses `OPENMIRROR_BRIDGE_TRANSFER_DIR` or a temp dir | `<name>.part` while receiving; renamed to `<name>` only after SHA-256 matches |
| Android incoming | app-private `filesDir/incoming` | Validated name only |
| Desktop SQLite | OS local app-data dir: `.../openmirror/app.db` | `app_settings`, `lan_endpoints`, `paired_devices`, `session_history`, `device_permissions` metadata only; no keys or content |
| Screenshots | User's browser download location | Frontend download of `screenshot-<serial>-<ts>.png`; backend does not write it |
| LAN discovery persistence | `lan_endpoints` table | `fingerprint_hex`, label, platform, capabilities, host, port, last_seen_at — no keys, secrets, or tokens |

File-name validation rejects empty names, names longer than 255 bytes, `.`,
`..`, and any control character, `/`, or `\`. Because the validated name is a
single path component, `dir.join(name)` cannot escape the target directory.
Whole-file SHA-256 is verified against the sender's header; a mismatch deletes
the partial file. The 16 GiB cap limits disk-exhaustion impact from one
transfer, though a peer can still send repeated transfers up to the cap.

## 7. Planned relay assumptions

No relay server, relay crate, or WAN transport exists in this tree. The
following are design assumptions to revisit when relay work starts:

- The relay is untrusted for confidentiality: it forwards OpenMirror ciphertext
  and never holds session keys or plaintext. End-to-end encryption is unchanged
  by relay use.
- The relay is trusted for availability and account authentication: it can
  drop, delay, or observe connection metadata (IP addresses, timing, sizes,
  account email). Sequence-number replay protection still rejects replayed
  frames.
- Planned account authentication: email + password hashed with
  Argon2id/bcrypt, Ed25519-signed JWT with 24 h TTL, verified before relay
  registration; rate limit 10 connection attempts/min per IP (TRD §2.7).
- The relay is optional and self-hostable (AGPL-3.0 per `NOTICE`); USB and LAN
  mirroring must never depend on it.

## 8. Out of scope and residual risk

- A compromised host or a compromised device (malware, root, or a user with
  authorized ADB shell) is outside the boundary: it can read screen content,
  use the OS keychain, or inject input directly.
- A user who confirms a mismatched SAS defeats MITM protection. The SAS is
  48 bits, intended for visual comparison, not long-term key verification.
- Android's identity wrapping key is non-exportable in AndroidKeyStore but can
  be used by the running app; root or full app-data access can read the
  ciphertext and trust prefs. Android key material is not explicitly zeroized
  (JVM GC); Rust key types zero on drop.
- LAN has no rate limiting before or during pairing; any LAN host can attempt
  handshakes or spoof mDNS records when LAN exposure is enabled (availability
  and privacy risk).
- `app.db` is not encrypted at rest (SQLCipher planned). It holds only settings
  and pairing/endpoint/session/permission metadata, never private keys or
  clipboard/notification content.
- iOS mirroring/control is not implemented in this tree.

## 9. Where these claims are checked

- Crypto primitives and replay/SAS behavior:
  `crates/core/tests/security_tests.rs`, `crates/core/src/crypto/*` tests.
- Keychain native-store guard: `crates/core/src/crypto/keystore.rs`.
- USB handshake and LAN TOFU/SAS: `crates/core/tests/quic_transport.rs`,
  `crates/core/tests/lan_discovery.rs`,
  `crates/desktop/src/commands/continuity/tests.rs`.
- Helper token and protocol: `android-server/.../InjectorProtocolTest.kt`,
  `DesktopTrustTest.kt`, `crates/core/tests/android_wire_contract.rs`.
- QR pairing URI/HMAC/proof, TTL, replay, failed-attempt overflow, identity
  mismatch and pairing-frame gating: `crates/core/tests/qr_pairing.rs`,
  `crates/core/tests/gen_vectors.rs`, `android-server/.../QrPairingTest.kt`.
- File transfer validation and digest handling:
  `crates/core/src/transport/file_transfer.rs` tests,
  `android-server/.../FileTransferTest.kt`.
- Per-device feature permissions (defaults, persistence, reset, live enforcement):
  `crates/core/src/storage/paired_devices.rs` tests,
  `crates/desktop/src/commands/continuity/tests.rs` (LAN allow/deny paths and
  USB gates), `crates/desktop/src/commands/devices.rs` tests,
  `android-server/.../DesktopTrustTest.kt`,
  `android-server/.../DevicePermissionsTest.kt`, and Playwright
  `crates/desktop/tests/flows/paired-devices.spec.ts` /
  `real-backend.spec.ts`.
- P0 trust invariants: `android-server/.../DeviceIdentityTest.kt` (stable
  identity, restart reconnect, rotation, fail-closed unreadable key),
  `ExposureDefaultsTest.kt` (loopback USB and opt-in LAN),
  `ZeroFramesBeforeConsentTest.kt` and the desktop session tests (no media
  before consent), `SessionTakeoverTest.kt` (active LAN session is not
  displaced), plus `crates/core/tests/android_wire_contract.rs`.
- Documentation matches behavior: `crates/core/tests/docs_contract.rs` asserts
  the privacy policy, security model, and README keep the loopback/opt-in LAN,
  stable Android identity, media-consent, and active-session claims and do not
  regress to stale statements.
