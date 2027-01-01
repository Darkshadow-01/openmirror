# v1 is minimal mirror and control only, Apache-2.0, iOS deferred

The v1 surface is screen mirroring, Android touch/keyboard/mouse control, LAN + USB, rotation, QR/USB pairing, and E2E trust, in one Apple-grade minimal window. Everything else (iOS app, audio, clipboard, notifications, files, relay server, CLI, recording, settings sprawl) is out of v1 and was deleted in the reset. The project stays Apache-2.0, free, local-only, with no accounts, telemetry, or paid tier in v1.

Amended by ADR 0005: encrypted Mirror Notification forwarding (Companion → Host) is in v1; every other exclusion above remains.

## Considered Options

- iOS read-only companion in v1: skipped until the mirror core ships; revisit in a later phase.
- Feature parity with NectarLink / scrcpy: rejected; the wedge is "just the phone screen, stays connected", not breadth.
