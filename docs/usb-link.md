# USB Link (AOA) hardware setup and verification

OpenMirror USB Link uses Android Open Accessory (AOA) mode so a phone without USB debugging
enabled can mirror and be controlled over a cable. The protocol and Trust rules are in
`docs/protocol-v1.md`. If AOA is unavailable or denied and USB debugging is enabled, the Host
falls back to the ADB Link (`docs/adb-link.md`); otherwise LAN QR pairing/reconnect still works
unchanged.

## Linux (one-time udev permissions)

The desktop user needs read/write access to the Android USB device before the AOA switch (its
normal vendor ID) and after it re-enumerates as an accessory (Google vendor ID `18d1`). Create
`/etc/udev/rules.d/51-openmirror-android.rules` (adjust `GROUP` to your desktop group if not
`plugdev`):

```udev
# Android devices in normal mode (AOA switch requests are sent to these)
SUBSYSTEM=="usb", ATTR{idVendor}=="18d1", MODE="0660", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="04e8", MODE="0660", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="22b8", MODE="0660", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="1004", MODE="0660", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="0fce", MODE="0660", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="12d1", MODE="0660", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="2717", MODE="0660", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="2a70", MODE="0660", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="22d9", MODE="0660", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="2d95", MODE="0660", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="2e04", MODE="0660", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="0bb4", MODE="0660", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="0b05", MODE="0660", GROUP="plugdev"
# AOA accessory mode re-enumeration (0x2d00..0x2d05)
SUBSYSTEM=="usb", ATTR{idVendor}=="18d1", ATTR{idProduct}=="2d0*", MODE="0660", GROUP="plugdev"
```

Then reload and replug the phone:

```sh
sudo udevadm control --reload-rules
sudo udevadm trigger
```

OpenMirror detaches any kernel driver bound to interface 0 when switching/claiming, so no
`usbfs` or ADB rule is required. If the kernel/driver still rejects the claim, look at the
desktop stderr `OpenMirror: USB:` line.

## Windows (one-time WinUSB binding)

AOA control requests and bulk pipes need a WinUSB driver for the Android device's interface 0;
the default Windows class driver does not forward vendor control requests. Binding is a
one-time step per phone/port (repeat if Windows assigns a new device instance):

1. Install [Zadig](https://zadig.akeo.ie/) (or use an equivalent WinUSB installer).
2. Connect the phone in normal mode (USB debugging does **not** need to be enabled).
3. In Zadig select the phone's USB interface (the composite/ADB/MTP device), choose **WinUSB**,
   and click **Replace Driver**. If the phone uses composite interfaces, bind the first
   interface; if OpenMirror reports `cannot claim USB interface 0` or `cannot open USB accessory`,
   rebind the device after it appears in accessory mode (`18d1:2d0x`).
4. Replug the phone and start OpenMirror desktop.

If binding is not possible or fails, the Host logs a `USB:` error and can still use the ADB
fallback if USB debugging is enabled (`docs/adb-link.md`), or keeps listening on LAN for QR
pairing. No driver installation is required on Linux or macOS beyond the udev permissions above.

## Manual hardware verification steps

Use a physical Android phone that is **not** in developer/USB-debugging mode and a USB data
cable (not charge-only).

1. Start the desktop app and confirm the LAN QR card is shown (baseline LAN still works).
2. Connect the phone to the desktop by USB. On first use allow the Android USB-accessory prompt
   if the system shows one.
3. Confirm the Host detects the phone, switches it into AOA accessory mode, and the phone
   re-enumerates as `18d1:2d0x` (`lsusb` on Linux, Device Manager on Windows).
4. On the phone, confirm the OpenMirror Companion launches/opens automatically from the
   accessory intent and shows the SAS screen (6-digit code + words).
5. Confirm the desktop shows the same 6-digit code + words. Confirm on both sides.
6. Confirm mirroring starts over USB: video is visible on the desktop, Host touch/key/scroll
   controls affect the phone, the phone shows the media-projection foreground notification, and
   Control works only after the encrypted session is connected.
7. Unplug the USB cable. Confirm the desktop stops showing the mirror and returns to a
   disconnected/reconnecting state; confirm the phone stops capture/control, returns to its
   pairing screen and keeps the desktop in Trusted desktops. If the trusted Host has a stored
   LAN endpoint the Companion schedules a backoff-bounded LAN fallback; otherwise it waits for
   replug.
8. Replug the cable. Confirm the phone auto-reconnects over USB (no QR, no SAS prompt) and
   mirroring/control resume (Android may prompt for MediaProjection consent again because capture
   stopped during reconnect); inspect the Trust record to confirm a USB-paired Host has no LAN
   endpoint address, while a LAN-paired Host keeps its endpoint after USB fallback.
9. While connected over USB, join the desktop LAN (or let mDNS resolve it): confirm the Link
   manager prefers LAN, tears down the old USB encrypted session/capture/control (this applies to
   both AOA and ADB Links), and reconnects on a fresh LAN handshake with no stale frame only when
   the Host mDNS `identity` TXT matches the pinned Host key. USB candidates attached while LAN is
   active are rejected/closed.
10. Pairing failure checks: reject the SAS on either side and confirm no Trust is saved; unplug
    during SAS and confirm the Companion returns cleanly with no Trust pinned.

## Current limitations / not automated

- AOA handshake detection/mode-switch logic, bulk-pipe framing, USB pairing (tokenless),
  Trust endpoint handling, and reconnect are covered by unit tests on both languages with fake
  links. The physical USB enumeration/control requests and Android accessory attach intent
  require a real Android device and USB cable and were not exercised in this environment.
- Windows WinUSB binding cannot be automated in code; it is a documented one-time manual step
  with LAN QR fallback as required.
- USB Link switchover is implemented in the Host/Companion state machines and covered with fake
  Link tests (`LAN > AOA > ADB`, strict priority, old Link teardown and fresh handshake/replay
  reset); physical hot-switch behavior and Android projection-consent timing still need a real
  device/cable smoke run. ADB fallback is separate (`docs/adb-link.md`) and runs only while no
  higher-priority link is attached and outgoing reconnect is not paused by End/Forget.
- mDNS discovery advertises the Host's 32-byte identity as base64url `identity` TXT; unknown or
  mismatched identities are ignored, and legacy TXT-less ads are skipped when multiple trusted
  Hosts exist. A manual Reconnect is available on the Companion Failed screen for trusted Hosts
  and on the Host's trusted-phone list; the Host's action resets backoff and resumes USB/ADB
  attempts to wait for the phone, since the Host cannot dial a LAN phone.
- Reconnect backoff is bounded at 500 ms initial, 30 s cap, with 0..=20% jitter, using
  millisecond delays end-to-end (no whole-second rounding of the initial 500 ms). Companion
  MediaProjection capture stops while reconnecting and requires a fresh system consent prompt
  before video resumes; control can reconnect without capture. Forget Trust removes the local
  pin/endpoint and sends an encrypted `TrustRevoke` over an established session so the peer
  forgets too; when the peer is offline the revoke is best effort only, so forget locally on
  that side as well.
