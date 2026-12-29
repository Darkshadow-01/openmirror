# OpenMirror Privacy Policy

_Last updated: 2026-12-18 (current Android-over-USB core)._

## The short version

OpenMirror mirrors your Android device's screen to your computer over USB.
Everything that travels between them is end-to-end encrypted, nothing routes
through a server we operate, and the app collects no telemetry.

## What travels between devices

- **Video and control traffic** (touch, key, keycode, scroll, rotate,
  screenshot requests) is end-to-end encrypted with X25519 +
  ChaCha20-Poly1305 over the ADB USB forward. No OpenMirror server is in the
  data path.
- **USB mirroring never routes through a cloud service or the LAN.** No
  telemetry, analytics, crash reporting, or session recordings are sent
  anywhere.

## What is stored on this computer

| Data | Where | Why / lifetime |
|---|---|---|
| Default `app_settings` rows (`theme_preference`, `auto_connect_usb`, `default_scale_mode`) | Local SQLite (`app.db`) | On this machine only |
| UI preferences (active app settings) | WebView `localStorage` | On this machine only |
| Desktop X25519 identity private key | OS keychain/service `openmirror`, account `desktop-identity` | Stable desktop identity; never written to SQLite |
| SAS fingerprints and session keys | Memory only | Cleared when the session ends |
| Diagnostic logs | Console/stdout only | **No log files are written to disk.** |
| Screenshots you take | Your chosen save location | Yours to manage — the app never re-reads or deletes them |

`app.db` lives in your OS application-data directory (`~/.local/share/openmirror/app.db`
on Linux). Pre-cleanup legacy tables are dropped on init; only `app_settings` is
retained. No session history, device registry, clipboard content, audio, or
recordings are persisted.

## Deletion

To remove everything: quit OpenMirror, delete the `openmirror` directory in
your OS application-data directory, clear the app's WebView site data
(`localStorage`), and remove the `openmirror` / `desktop-identity` entry from
your OS keychain if you want the desktop identity rotated.

## Changes

Material changes to this policy will be recorded in this file with an
updated date.
