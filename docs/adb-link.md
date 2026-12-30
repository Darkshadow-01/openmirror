# USB Link over ADB fallback

ADB Link is the optional USB fallback for phones with **USB debugging** enabled. It carries the
same framed end-to-end encrypted protocol as LAN and AOA over an `adb reverse` TCP loopback
connection; only the byte transport differs. See `docs/protocol-v1.md` for the wire format and
`docs/usb-link.md` for AOA (which works without developer options and is preferred when available).

## How it works

The Host background worker runs while no LAN/AOA link is attached:

1. `adb devices -l` finds an online (`device`) Android phone. `unauthorized` and `offline` devices
   show a visible status and are not launched.
2. `adb -s <serial> reverse --remove tcp:<port>` then
   `adb -s <serial> reverse tcp:<port> tcp:<port>` maps the phone's loopback port to the Host's
   existing TCP listener (re-run on every retry and reconnect so a restarted adb server recovers).
3. `adb -s <serial> shell am start -n com.openmirror.app/.MainActivity --es openmirror.adb.port <port> --es openmirror.pairing_payload <json>`
   foregrounds the Companion with the port and the Host's current one-time pairing payload.
4. The Companion either pairs with the one-time payload and matching SAS, or reconnects a trusted
   Host via the normal encrypted `Handshake` exchange (no pairing secret needed after Trust).
   Video, control, and heartbeats use the same encrypted frames as LAN/AOA.

If the phone unplugs, the link drops, the Host clears the stale frame and shows the ADB status;
replugging or re-launching re-runs reverse and `am start`. If `adb` is missing from `PATH`, the
Host shows `USB Link (ADB) unavailable: adb not found on PATH` and LAN QR/AOA continue to work.
`adb` must be on `PATH` (for example `~/.local/bin/adb` or Android platform-tools).

## Manual hardware verification steps

Requires a physical Android phone, a USB data cable, and `adb` installed on the Host.

1. On the phone enable **Developer options > USB debugging**. Connect the cable and accept the
   **Allow USB debugging** RSA prompt on the phone (keep this computer authorized).
2. Confirm `adb devices -l` shows the serial in `device` state on the desktop.
3. Start the Host (`cargo run -p openmirror-desktop`) and install/launch the Companion APK if
   needed. On the Host pairing card confirm the visible ADB status moves to waiting/connected.
4. Confirm the Host sets up `adb reverse` and runs `am start` (logcat or `adb shell dumpsys activity`
   shows `MainActivity` with `openmirror.adb.port`), and the Companion opens to the SAS screen.
5. Confirm both devices show the same 6-digit code + words, then confirm on both. Confirm Trust is
   pinned on both (Host `trust.json` and Companion Trusted desktops) and video/control/heartbeats
   flow over the encrypted ADB Link.
6. Unplug the USB cable. Confirm the Host clears the mirror and shows reconnecting/disconnected
   status; confirm the Companion returns to the pairing screen and keeps Trust.
7. Replug the cable (still authorized for USB debugging). Confirm the Host re-runs reverse and
   `am start`; the Companion auto-reconnects over loopback without a new QR/SAS prompt, and
   video/control resume.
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

- Physical ADB transport, Android RSA authorization, `adb reverse`, and `am start` intent delivery
  are hardware/device dependent and were not exercised in this environment. Parsing, command
  construction, state transitions, and Companion intent/controller behavior are covered by Rust
  and Kotlin JVM tests with fake adb/link seams.
- The `adb` executable is expected on `PATH`; Windows/macOS paths and platform-specific `adb`
  installation are untested. Use Android platform-tools (Windows may require the USB driver
  installed by adb).
- USB Link manager preference/backoff/switchover between LAN/AOA/ADB (#133) is not implemented;
  the Host runs ADB setup only while no link is attached.
- First-contact ADB pairing uses the one-time pairing payload delivered in the `am start` intent
  extra (still SAS-confirmed), while AOA USB pairing is tokenless. No protocol or crypto changes
  are involved.
