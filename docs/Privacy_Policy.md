# OpenMirror Privacy Policy

_Last updated: 2026-10-10 (session recording removed from the app). This text is mirrored in the app under
Settings → Privacy (G3, Mirror View plan §11). The two must stay in sync —
`tests/flows/privacy-settings.spec.ts` pins the shared key claims in both._

## The short version

OpenMirror mirrors your device's screen to your computer. Everything that
travels between them is end-to-end encrypted, nothing routes through a
server we operate, and the app collects no telemetry. What data exists
lives on your own machine, under a retention window you control.

## What travels between devices

- **Video and control traffic** is end-to-end encrypted (session keys
  established by authenticated handshake; see `docs/TRD`).
- **Clipboard text you explicitly send** (the toolbar's send-clipboard
  control) travels inside that same end-to-end encrypted control channel,
  used only to set your phone's clipboard — never stored on this computer,
  never in logs, history, or crash reports.
- **USB and LAN mirroring never route through a cloud service.** There is
  no OpenMirror server in the data path — there is no OpenMirror server.
- **Local device discovery** (WiFi mode) announces and finds devices with
  mDNS on your own network. This never leaves the LAN and carries no
  session data.
- **iOS is view-only (Year 1); Android allows input control (Year 1).**

## What is stored on this computer

| Data | Where | Why / lifetime |
|---|---|---|
| Session history (start/end times, transport, latency, bytes, fingerprints — and, only if you opt in below, control events tied to a session) | Local SQLite (`app.db`) | Under the retention window below; exportable by you from the CLI (`openmirror sessions export --format json`) — the dashboard's "Recent Sessions" list is in-memory only and clears on restart or when you clear history |
| Paired-device registry (serial, name, first seen) | Local SQLite (`app.db`) | Recognize your own devices; kept until you delete app data (there is no in-app removal yet) |
| Trusted-device public keys (TOFU pins) | `~/.openmirror/trusted_peers` | Trust state; remove individually via Settings → Security |
| Pinned device certificate fingerprints | `~/.openmirror/known_hosts` | Detect a device whose key changed since first use |
| App + privacy settings, including the retention window and the diagnostic opt-ins below | `app_settings` table inside `app.db` | Single source of truth for privacy flags — not `localStorage` |
| UI preferences (theme, view options, verification requirements) | WebView `localStorage` | On this machine only; never sent anywhere |
| Screenshots you take | Your browser/WebView download location | Yours to manage — the app never re-reads or deletes them |
| Diagnostic logs | Console/stdout only | **No log files are written to disk.** |

(`<data>` is your OS application-data directory, e.g.
`~/.local/share/` on Linux, `~/Library/Application Support/` on macOS.)

## Retention and deletion

- **Session history** is kept for the window selected in
  Settings → Privacy (default **30 days**; options: 7, 30, 90, Forever).
- Enforcement runs **at app launch, hourly, and immediately when you
  change the window** — expired session rows (with their session-bound
  control events and notifications) are deleted automatically.
- OpenMirror no longer creates recordings. Any recordings left behind by
  older versions of the app (in `<data>/openmirror/recordings/`) are still
  deleted by the retention window above.
- Screenshots are never touched by retention — they are yours to manage.
- **"Clear session history"** (Settings → Privacy) deletes all session
  history immediately, behind an explicit confirmation. Paired devices and
  trusted-device keys are not affected.
- **To remove everything:** quit OpenMirror and delete both directories:
  1. Your OS application-data directory above — contains `app.db`
     (including the `app_settings` and history tables) and, if you used a
     version with session recording, a `recordings/` folder.
  2. `~/.openmirror/` — contains `trusted_peers` (trust pins) and
     `known_hosts` (pinned certificate fingerprints).
  UI preferences live in WebView `localStorage` and are removed with the
  app's site data.

## Telemetry and crash reporting

- **No telemetry — outside the optional crash reporter below.** OpenMirror
  sends no usage data, no analytics, no identifiers anywhere. This is
  checked by tests in this repository (source-level pattern scan of the
  build); the one sanctioned outbound path is the crash reporter, which is
  compiled out by default and gated by the consent toggle below.
- **Control-input audit is off by default.** Touch down/up, key, scroll,
  rotate, and clipboard-send events (recorded only as event kind and time —
  never the clipboard content) are written to session history only when you
  opt in under Settings → Privacy; the choice itself is stored in
  `app_settings` (single source, not `localStorage`), rows stay on this
  computer, and they follow the retention window above.
- **Crash reporting is off.** The optional `crash-report` feature (Sentry)
  is not compiled in by default and additionally requires a `SENTRY_DSN`
  at build time (or in the process environment). Even in such a build, the
  reporter initializes only when you opt in under Settings → Privacy
  (consent takes effect at the next launch; turning it off stops reporting
  immediately). Without that opt-in nothing is ever sent.
- **What a crash report contains, if you opt in:** the crash message and
  stack trace, app version, OS and device metadata (kernel, architecture),
  the machine's hostname, and the list of loaded libraries — no session
  content, no video, no keys.

## Changes

Material changes to this policy will be recorded in this file with an
updated date. The version shipped in the app is the one displayed under
Settings → Privacy.
