# Headless CLI v0

The `openmirror` binary links `openmirror-core` and drives one live, encrypted
session from the terminal. Device traffic uses the same USB encrypted stream or
LAN QUIC path as the desktop app; there is no plaintext transport mode.

Build it with:

```bash
cargo build -p openmirror-cli
# binary: target/debug/openmirror
```

## Commands

```text
openmirror [--json] connect <device> [--transport usb|wifi] [--port <port>]
openmirror [--json] disconnect
openmirror [--json] status
openmirror [--json] diagnose
openmirror [--json] trust --sas "<six words>"
openmirror [--json] input tap <x> <y>
openmirror [--json] input key <keycode>
openmirror [--json] input scroll <hscroll> <vscroll>
openmirror [--json] input device <screen-off|stay-awake-on|stay-awake-off|power|volume-up|volume-down>
openmirror [--json] screenshot [--output <path>]
openmirror completions <bash|zsh|fish>
openmirror help
openmirror version
```

- `connect` starts a detached session process and keeps it alive between CLI
  invocations. Only one session is active per state directory.
- `status` always exits `0`; when no session exists it reports `not connected`.
- `diagnose` always exits `0` and prints the redacted connectivity report shared
  with the desktop Settings → Diagnostics panel (see below).
- `disconnect` ends the session. It is idempotent when nothing is connected.
- Coordinates are device pixels. `input key` takes an Android keycode and sends
  down+up; `input tap` sends down+up; `input scroll` sends one encrypted
  `ScrollEvent`. `input device` sends one kind-only `DeviceControl` event
  (screen off, stay-awake on/off, power, volume up/down; accepts hyphen or
  underscore spelling) over the same SAS-gated encrypted control path; unknown
  actions fail as usage errors and nothing sensitive is logged.
- `screenshot` defaults to `screenshot.png` and writes the PNG returned by
  `adb shell screencap -p` for the session target. It requires the `usb`
  transport target to be an ADB serial (USB, or an ADB-over-TCP serial), and
  returns `unsupported_transport` on a LAN-only session.
- `completions` prints a small bash, zsh, or fish completion script.
- `input device` follows the same CLI v0 transport rule as the other input
  commands: USB only today (`unsupported_transport` on LAN). Device/OEM support
  for screen-off, stay-awake, and hardware keys depends on Android shell/helper
  APIs; unsupported paths log and no-op on the helper side. `input device`
  requires SAS verification like every other input command.

### Transports

- `usb` (default): the target is an ADB serial (including an ADB-over-TCP
  serial). The CLI creates the ADB forward `tcp:<port> -> tcp:<port>` (default
  port `7100`, matching the desktop), then performs the core X25519 handshake
  and encrypted video/control session. The Android server must already be
  running and permission granted on the device. This is the supported transport
  for `input` (including `input device`) and `screenshot` in CLI v0.
- `wifi` (`--transport wifi`, alias `lan`): the target is `host` or
  `host:port` (default port `7200`). The CLI connects with the core QUIC
  transport using the desktop identity from the OS keychain. A previously pinned
  peer key unlocks automatically; a first pairing waits for SAS confirmation.
  A pinned key mismatch fails closed. `connect`, `status`, `trust`, and
  `disconnect` work over this path; `input` and `screenshot` return
  `unsupported_transport` because Android LAN control injection is not wired
  end-to-end yet and screenshots use an ADB serial.

## SAS trust (required before input or screenshot)

`connect` and `status` show the six-word SAS for the session. Compare it with
the device, then confirm it:

```bash
openmirror connect SER123
# sas: word1 word2 word3 word4 word5 word6
openmirror trust --sas "word1 word2 word3 word4 word5 word6"
openmirror input tap 540 1200
```

On an Android device, also accept the device-side SAS/trust prompt if shown;
the device enforces its own TOFU trust gate independently.

The comparison is whitespace- and case-insensitive, but all six words must
match. Input and screenshot return `sas_not_verified` until `trust` succeeds;
a wrong guess returns `sas_mismatch` and leaves the session locked. For LAN
first pairing, `trust` also pins the peer key in the OS keychain. The CLI never
logs session keys or private key material.

## `--json` output

`--json` may appear anywhere in the argument list. Success output is a single
JSON object with `"ok": true`; errors are printed to stdout with
`"ok": false` (human errors go to stderr).

Session commands (`connect`, `disconnect`, `status`, `trust`):

```json
{
  "ok": true,
  "connected": true,
  "serial": "SER123",
  "transport": "usb",
  "port": 7100,
  "sas": "word1 word2 word3 word4 word5 word6",
  "sas_verified": true,
  "route": "usb_active",
  "key_epoch": 1
}
```

When disconnected, `connected` is `false` and the other fields are `null`
(`sas_verified` is `false`). `route` and `key_epoch` are present while a
session is active; latency, ABR bitrate and last-error fields are present only
when the CLI has measured or observed them.

Input:

```json
{"ok": true, "action": "tap", "x": 10.0, "y": 20.0}
{"ok": true, "action": "key", "keycode": 66}
{"ok": true, "action": "scroll", "hscroll": -1.0, "vscroll": 2.0}
{"ok": true, "action": "device_control", "control": "stay_awake_on"}
```

Screenshot:

```json
{"ok": true, "output": "shot.png", "bytes": 12345}
```

Errors:

```json
{"ok": false, "error": {"code": "not_connected", "message": "no active session (run 'openmirror connect <device>')"}}
```

Common error codes: `usage`, `not_connected`, `already_connected`,
`connect_failed`, `sas_not_verified`, `sas_mismatch`, `peer_key_mismatch`,
`keychain`, `unsupported_transport`, `send_failed`, `screenshot_failed`,
`screenshot_write`, `timeout`.

## Connection diagnostics

`openmirror diagnose` (and `openmirror diagnose --json`) runs the same
`openmirror-core` diagnostics engine as desktop Settings → Diagnostics. It
never needs the session daemon to be running; without a session it reports
honest `unavailable` checks and exit code `0`.

The report has two parts:

- `session`: live facts from the active session when available — `connected`,
  `transport`, `port`, `route` (`usb_active`, `lan_fallback`,
  `promoting_usb`, …), `key_epoch`, `sas_verified`, `rtt_ms`,
  `abr_bitrate_kbps`, and `last_error` (a stable slug such as
  `screenshot_failed`, never free text). Fields the caller cannot measure are
  `null` in JSON and `Unavailable` in the desktop panel; nothing is guessed.
- `checks`: fixed `id`/`status` (`ok`, `warn`, `error`, `unavailable`) /
  `summary` / `hint` entries. Each check is described below.

| Check id | What it verifies | Typical failure and hint |
|---|---|---|
| `adb` | Local ADB server (`127.0.0.1:5037`) is reachable and lists attached devices | ADB server missing/unreachable (`error`) or zero/unauthorized/offline devices (`warn`); hint covers installing Platform Tools, `adb start-server`, USB debugging and accepting the RSA prompt |
| `keychain` | System keychain / Secret Service can be opened for the desktop identity and trust pins | Keychain locked or unavailable (`error`); hint asks to unlock gnome-keyring/KWallet/Keychain |
| `mdns` | mDNS browse (UDP 5353, 1.2 s window) finds OpenMirror LAN advertisers | No devices (`warn`) or browse failed (`error`); hint covers same non-isolated network, Android service running, and UDP 5353 |
| `lan_reachability` | TCP connect to the active LAN peer, or the first mDNS result, on its LAN port (default 7200) | Peer not reachable (`error`) or no target (`unavailable`); hint covers same network, Android service, TCP 7200, VPN/isolation |
| `listening_port` | For USB sessions, local forwarded port (default 7100) is listening on `127.0.0.1`; LAN clients expect no local listener | Connected session with closed port (`error`) or no session (`warn`); hint covers reconnect/`adb forward tcp:7100 tcp:7100`. LAN session reports `unavailable` with a phone-side firewall hint |
| `firewall` | Correlates mDNS/LAN failures and a failed ADB server into likely firewall/network guidance | Warns with the relevant UDP 5353, TCP 7200 and local TCP 5037 allowance hints; `ok` when no likely indicators are present |
| `trust_pin` | Every paired fingerprint and the active/discovered LAN peer fingerprint has a keychain trust pin | Missing pin (`warn`), unreadable keychain (`error`), or no candidate (`unavailable`); hint asks to compare the six-word SAS and verify to pin |

Redaction is enforced in core before output: hostnames, addresses, serials,
fingerprints, keys, tokens and clipboard text never enter the report. Live
session strings are reduced to short lowercase slugs (`[a-z0-9_-]`); invalid
values are dropped. Checks only carry fixed guidance and counts.

`diagnose --json` shape:

```json
{
  "ok": true,
  "version": 1,
  "session": {
    "connected": true,
    "transport": "usb",
    "port": 7100,
    "route": "usb_active",
    "key_epoch": 1,
    "sas_verified": true,
    "rtt_ms": null,
    "abr_bitrate_kbps": null,
    "last_error": "timeout"
  },
  "checks": [
    {
      "id": "adb",
      "status": "ok",
      "summary": "1 ADB device(s) ready",
      "hint": null
    }
  ]
}
```

## Exit codes

| Code | Meaning |
|------|---------|
| 0 | success (`status` and idempotent `disconnect` included) |
| 1 | runtime or session error |
| 2 | usage error (bad flags, missing/extra arguments) |

## State and environment

The session process listens on a per-user local socket (`session.sock` under
the data directory, mode `0600`) and keeps a `0600` `session.json` containing
the PID, endpoint, and a random per-session IPC token. Override the directory
with `OPENMIRROR_CLI_STATE_DIR` (useful for isolated automation/tests).

`crates/cli` intentionally covers only the Headless CLI v0 slice. Commands in
the longer Phase 9 plan (`devices`, `input swipe`, `input text`, `sessions`,
`diagnose`, and the gRPC API) are deferred. Per-device video quality/codec
settings (#101) are desktop-only in this tree; CLI flags and commands for video
settings are deferred.
