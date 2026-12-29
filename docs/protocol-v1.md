# OpenMirror protocol v1 (Pairing, Trust, encrypted session)

This is the cross-language contract between Rust `crates/core` and the Kotlin Companion.
All byte arrays in JSON are **base64url without padding**. All multi-byte integers inside
binary envelopes are **little-endian** unless stated otherwise (nonces use big-endian via
`Nonce::from_seq_and_stream`).

## Roles and directions

- Role codes: `Host = 0`, `Companion = 1` (JSON strings `"host"`, `"companion"`).
- Direction codes / stream ids: `HostToCompanion = 1`, `CompanionToHost = 2`.
- Session keys come from `derive_session_keys(ephemeral_shared)`:
  - `d2s` (`openmirror-v1-d2s-enc`) = **Companion -> Host** (`companion_to_host`)
  - `s2d` (`openmirror-v1-s2d-enc`) = **Host -> Companion** (`host_to_companion`)

## Wire frames

Existing `wire.rs` framing stays the outer byte stream:
`[u32 LE payload_len][u8 FrameKind][payload]`, max payload 16 MiB.

`FrameKind`: `Pairing=0x01`, `Video=0x02`, `Control=0x03`, `ControlAck=0x04`,
`Heartbeat=0x05`, `Handshake=0x06`.

- `Pairing` frames carry unencrypted `PairingMessage` JSON during initial pairing.
- `Handshake` frames carry unencrypted `SessionHandshakeMessage` JSON on reconnect.
- All other frame kinds carry an encrypted envelope as their payload once a session is active.

## QR Pairing payload

JSON UTF-8 string; default TTL 120 s, maximum 300 s; token is 16 random bytes.

```json
{"version":1,"address":"192.168.1.20","port":47654,"token":"EREREREREREREREREREREQ","issued_at":1700000000,"expires_at":1700000120,"host_public_key":"_TOE4TKtAqVsePRVR-5AA43HkAK5DSntkOCO7nYq5xU"}
```

- `version`: must be `1`.
- `address`: non-empty Host LAN address string.
- `port`: non-zero u16.
- `token`: base64url of 16 bytes, one-time pairing token.
- `issued_at` / `expires_at`: Unix seconds; `expires_at > issued_at` and difference <= 300.
- `host_public_key`: base64url of the Host's 32-byte X25519 identity public key.
- Expired payloads (`now >= expires_at`) must be rejected and never pin Trust.

## Pairing handshake messages (JSON in `Pairing` frames)

Internally tagged with `"type":"hello" | "response" | "confirm"`:

```json
{"type":"hello","version":1,"role":"companion","identity_public_key":"<b64url32>","ephemeral_public_key":"<b64url32>","token_proof":"<b64url32>"}
```

```json
{"type":"response","version":1,"role":"host","identity_public_key":"<b64url32>","ephemeral_public_key":"<b64url32>","token_proof":"<b64url32>"}
```

```json
{"type":"confirm","version":1,"role":"companion","sas_confirmed":true,"confirm_mac":"<b64url32>"}
```

Each side generates a fresh X25519 **ephemeral** keypair per handshake and has a long-term
X25519 **identity** keypair. The Host identity public key must match the QR payload.

Token proof (HMAC-SHA256, key = 16-byte token, 32-byte tag):

```
msg = "openmirror-v1-token-proof"
    || role_code(1B)
    || identity_public_key(32B)
    || ephemeral_public_key(32B)
```

Companion sends `Hello` with its keys/proof; Host checks token and freshness, replies `Response`
with its keys/proof. Companion checks the Host identity key equals the QR key and the Host proof.

Key material:

- Ephemeral shared secret: `X25519(own ephemeral private, peer ephemeral public)`.
  Session keys: `derive_session_keys(ephemeral_shared)` as above.
- Static identity shared secret: `X25519(own identity private, peer identity public)`.
  Used only as the HMAC key for confirmation.
- Transcript hash (SHA-256, 32 bytes), host keys first:

```
transcript = SHA256(
  "openmirror-v1-pairing-transcript"
  || host_identity(32B) || host_ephemeral(32B)
  || companion_identity(32B) || companion_ephemeral(32B)
)
```

- SAS: `compute_combined_fingerprint(host_identity, companion_identity)` (sorted keys), then the
  existing 6-word SAS mapping. For compact UI, the 6-digit SAS is the big-endian u32 of the
  first 4 fingerprint bytes modulo 1,000,000, zero-padded (`000000`..`999999`). Pinned key
  identity is the peer's identity key.
- Confirm MAC (HMAC-SHA256, key = static identity shared secret):

```
msg = "openmirror-v1-confirm"
    || transcript(32B)
    || role_code(1B)
    || 0x01
```

Both sides must explicitly confirm the matching SAS (`confirm` frame with `sas_confirmed=true`)
before Trust is pinned. Failed, cancelled, or expired pairing pins no Trust.

## Trust store

`TrustStore` records hold only `public_key` (peer identity public key), `name`, optional
`endpoint {address, port}`, and `paired_at` Unix seconds. Never store private keys.

`FileTrustStore` JSON:

```json
{"version":1,"peers":[{"public_key":"<b64url32>","name":"Pixel 9","endpoint":{"address":"192.168.1.44","port":47654},"paired_at":1700000000}]}
```

Writes are atomic (temp file + rename) with mode `0600` on Unix.

## Encrypted session envelope

For a session frame, the outer `Frame.kind` stays the real kind (`Video`, `Control`, ...).
The outer payload is:

```
[8B seq LE][ciphertext data][16B Poly1305 tag]
```

- `seq` starts at 1 and increments by 1 for each sent frame in that direction.
- Nonce (12B) = `Nonce::from_seq_and_stream(seq, direction_stream_id)`:
  `seq.to_be_bytes()[8] || stream_id.to_be_bytes()[4]`.
- Key = `d2s` for Companion->Host, `s2d` for Host->Companion.
- AAD = `"openmirror-v1-frame" || frame_kind_byte || direction_code || seq.to_le_bytes()[8]`.
- Receiver decrypts with the incoming direction, then applies the monotonic replay guard keyed
  by `(epoch=0, stream_id=direction)`. Replayed/rolled-back frames are rejected. Only update the
  guard after authenticated decryption succeeds.
- Plaintext max size = `16 MiB - 8 - 16` bytes; shorter than `8 + 16` is malformed.

## Reconnect handshake (JSON in `Handshake` frames)

No QR/token is used; both identity keys must already be pinned. Same fresh ephemeral exchange,
but transcript domain is `"openmirror-v1-session-transcript"` and confirm MAC message is the same
`"openmirror-v1-confirm"` construction with that transcript. Messages:

```json
{"type":"hello","version":1,"role":"companion","identity_public_key":"<b64url32>","ephemeral_public_key":"<b64url32>"}
{"type":"response","version":1,"role":"host","identity_public_key":"<b64url32>","ephemeral_public_key":"<b64url32>"}
{"type":"confirm","version":1,"role":"host","key_confirmation":"<b64url32>"}
```

Responder rejects a `hello` whose identity key is not in its Trust store. Initiator rejects a
`response` whose identity key differs from the pinned peer. Both exchange confirm MACs; only
then are session keys usable. Each reconnect has fresh ephemeral keys, so session keys and
sequence spaces reset safely without reusing AES/ChaCha nonces.

## Session state machine

`Disconnected -> Pairing -> Connected` (or back to `Disconnected` on failure),
`Disconnected -> Connecting -> Connected`, `Connected -> Reconnecting -> Connecting`,
and `connect_failed` goes to `Reconnecting` when a peer is known else `Disconnected`.
`can_send_control()` is true only in `Connected`. Connecting/reconnecting requires the peer key
to exist in the Trust store.
