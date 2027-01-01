# USB Link over ADB fallback

ADB Link is the optional USB fallback for phones with **USB debugging** enabled. It carries the
same framed end-to-end encrypted protocol as LAN and AOA over an `adb reverse` TCP loopback
connection; only the byte stream differs. See `docs/protocol-v1.md` for the wire format and
`docs/usb-link.md` for AOA (which works without developer options and is preferred when available).

## How it works

The Host background worker prefers LAN then AOA; ADB setup runs only while no higher-priority
link is attached, outgoing reconnect is not paused by End/Forget, and retry backoff allows:

1. `adb devices -l` finds an online (`device`) Android phone. `unauthorized` and `offline` devices
   show a visible status and are not launched.
2. `adb -s <serial> reverse --remove tcp:<port>` then
   `adb -s <serial> reverse tcp:<port> tcp:<port>` maps the phone's loopback port to the Host's
   existing TCP listener (re-run on every retry and reconnect so a restarted adb server recovers).
   A reverse setup failure shows `ReverseFailed` and schedules the same bounded retry backoff as
   a launch failure (2 s, 4 s, ... capped at 10 s, plus 0..=20% jitter), not every 1 s scan.
3. `adb -s <serial> shell am start -n com.openmirror.app/.MainActivity --es openmirror.adb.port <port> --es openmirror.pairing_payload <json>`
   foregrounds the Companion with the port and the Host's current one-time pairing payload.
4. The Companion either pairs with the one-time payload and matching SAS, or reconnects a trusted
   Host via the normal encrypted `Handshake` exchange (no pairing secret needed after Trust).
   If the Host supplies a pairing payload that is malformed or undecodable, the Companion fails
   explicitly and does not connect or fall back to the most recent trusted Host; only an absent
   payload uses the most recent trusted Host.
   Video, control, and heartbeats use the same encrypted frames as LAN/AOA.

The Companion marks ADB launches as USB Links even though they use a loopback TCP connection, so
LAN discovery can preempt an active ADB session (matching the pinned Host's mDNS `identity`) with
a fresh LAN handshake exactly like AOA. If the phone unplugs, the link drops, the Host clears the
stale frame, schedules bounded backoff, and shows the ADB status; replugging or re-launching
re-runs reverse and `am start` after the backoff/pause gate allows. AOA is preferred over ADB:
after an AOA probe attempt the Host briefly holds ADB so AOA can attach first; LAN always preempts
both. When LAN or AOA preempts an active or waiting ADB Link, or when the Host shuts down
gracefully, the Host stops the ADB manager, removes the reverse mapping, and clears its
status/retry state. The Host's trusted-phone
Reconnect action resets backoff and re-attempts ADB/AOA/USB reconnect so the Companion can dial
in again. If `adb` is missing
from `PATH`, the Host shows `USB Link (ADB) unavailable: adb not found on PATH` and LAN QR/AOA
continue to work. `adb` must be on `PATH` (for example `~/.local/bin/adb` or Android
platform-tools).

## Manual hardware verification steps

Requires a physical Android phone, a USB data cable, and `adb` installed on the Host.

1. On the phone enable **Developer options > USB debugging**. Connect the cable and accept the
   **Allow USB debugging** RSA prompt on the phone (keep this computer authorized).
2. Confirm `adb devices -l` shows the serial in `device` state on the desktop.
3. Start the Host (`cargo run -p openmirror-desktop`) and install/launch the Companion APK if
   needed. On the Host pairing card confirm the visible ADB status moves to waiting/connected.
4. Confirm the Host sets up `adb reverse` and runs `am start` (logcat or `adb shell dumpsys activity`
   shows `MainActivity` with `openmirror.adb.port`), and the Companion opens to the SAS screen.
5. Confirm both devices show the same 6-digit SAS + words, then confirm on both. Confirm Trust is
   pinned on both (Host `trust.json` and Companion Trusted desktops) and video/control/heartbeats
   flow over the encrypted ADB Link.
6. Unplug the USB cable. Confirm the Host clears the mirror and shows reconnecting/disconnected
   status; confirm the Companion stops capture/control, returns to the pairing screen and keeps
   Trust. If a LAN endpoint was stored, confirm the Companion falls back to LAN with backoff.
7. Replug the cable (still authorized for USB debugging). Confirm the Host re-runs reverse and
   `am start`; the Companion auto-reconnects over loopback without a new QR/SAS prompt, and
   video/control resume (accept the MediaProjection consent prompt again if shown because capture
   stopped during reconnect).
8. Failure checks:
   - Temporarily rename `adb` out of `PATH`: Host shows `USB Link (ADB) unavailable: adb not found...`
     while LAN QR pairing still works.
   - Revoke USB debugging authorizations or connect a new phone without accepting the RSA prompt:
     Host shows `unauthorized` (no launch) until the prompt is accepted.
   - Kill `adb` or unplug mid-session/forward: Host shows a setup/launch failure or disconnected
     status and retries with backoff; LAN remains available.
   - Reject the SAS on either side or let the one-time payload expire before confirming: no Trust
     is pinned and retry works.

## Limitations / not automated

- Physical ADB Link, Android RSA authorization, `adb reverse`, and `am start` intent delivery
  are hardware/device dependent and were not exercised in this environment. Parsing, command
  construction, state transitions, and Companion intent/controller behavior are covered by Rust
  and Kotlin JVM tests with fake adb/link seams.
- The `adb` executable is expected on `PATH`; Windows/macOS paths and platform-specific `adb`
  installation are untested. Use Android platform-tools (Windows may require the USB driver
  installed by adb).
- Link preference order is LAN > AOA > ADB with bounded 500 ms..30 s reconnect backoff and
  End/Forget pause, covered by Rust/Kotlin headless tests. Physical hot-switch timing, ADB
  re-launch latency, and Android per-session MediaProjection consent still require real-device
  smoke verification. Forget Trust removes the local pin/endpoint and sends an encrypted
  `TrustRevoke` over an established session so the peer forgets too; if the peer is offline the
  revoke cannot be delivered, so forget locally on that side as well.
- First-contact ADB pairing uses the one-time pairing payload delivered in the `am start` intent
  extra (still SAS-confirmed), while AOA USB pairing is tokenless. No protocol or crypto changes
  are involved.
