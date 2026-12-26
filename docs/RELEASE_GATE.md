# OpenMirror Release Gate

**RC scope freeze (v0.2.0-rc.1):** no new features. Only release blockers,
security issues, failing smoke/tests, and signing/publishing issues may change
the release branch until the gate below passes.

This file is the hard release gate. Any row that is not `GREEN` or an explicit
`EXCEPTION: <approver> — <reason>` blocks release. `PENDING`, `RED`, and
`BLOCKED` do not ship; readiness is never assumed. Tagged CI may build and
attach assets to a draft release, but `scripts/publish-release.sh <tag>` runs
`scripts/release-gate.sh` and refuses to un-draft the release unless every row
is green or explicitly excepted.

## Gate

| ID | Release item | Status | Evidence / owner |
|---|---|---|---|
| G1 | Production Android signing keystore in CI secrets (not the throwaway validation key) | RED | Production keystore, passwords, alias, and custody are not provided. GitHub secrets still hold the throwaway validation signing material last updated 2026-12-25T12:20Z. Owner: release maintainer. |
| G2 | Release APK rebuilt and verified with the production key | RED | Blocked by G1. Current CI/tag artifacts were signed with the throwaway validation key and must not be published. |
| G3 | Release CI matrix green on the release commit | PENDING | The `v0.2.0-rc.1` tag workflow on `d919efe` completed green (all 6 jobs including draft release) at 2026-12-25T16:50Z, but `d919efe` predates release fixes `fbd6826`, `211cac7`, the SAS display parity fix, and release-gate hardening. Needs a new RC tag after the final release commit. |
| G4 | Physical Android clean install → launch → consent → USB connect → trust → mirror screenshot | GREEN | 2026-12-25, OnePlus IV2201 (serial redacted), Android 13, CI test-signed APK `d919efe` SHA256 `55c4b7dd...6f12f52e`. Uninstalled old app, installed clean, granted notifications/audio, accepted MediaProjection, service foreground, TCP 7100 + UDP/QUIC 7200 listeners, single VirtualDisplay 1080x2400 feeding 2 encoders. CLI USB connect → SAS `brain awkward avoid alone buyer antenna` → trust → screenshot 1080x2400 non-blank → status → disconnect. Test-signed only; production artifact still requires G1/G2/G10. |
| G5 | Physical Android real LAN QUIC handshake + SAS derivation | GREEN | 2026-12-25 after `fbd6826` (client offers only secp256r1 for Android kwik/agent15). Before the fix: TLS alert 47 `key share named group not supported`. After: `openmirror connect 192.168.1.80 --transport wifi --port 7200` connected over live LAN, `trust` verified, `disconnect`; observed Android logs "QUIC listener started on port 7200". Second physical run after SAS parity fix showed matching six-word SAS `alert beyond busy address actual buddy`; CLI v0 still has no LAN screenshot or LAN input. |
| G6 | Physical Android on-device LAN trust acceptance + encrypted LAN video mirror in desktop UI | PENDING | On-device trust acceptance is verified on physical Android: matching six-word notification, tapped Trust, logs/notification switched to "Trusted desktop … control enabled". The remaining part—desktop UI pairing over LAN and encrypted LAN video mirror against the physical device—was not exercised because CLI v0 has no LAN video/screenshot/input. |
| G7 | Full 50-row hardware smoke checklist on physical Android hardware | PENDING | Only clean-install/launch/USB mirror/LAN handshake/SAS trust rows above were exercised. Keyboard/modifiers/Unicode, UHID/HID, audio, device controls, clipboard, notifications/quick reply, file transfer, unplug/handoff, per-device video settings, and OEM/API rows in `docs/PHASE_2_HARDWARE_SMOKE.md` remain pending. |
| G8 | macOS interactive installer install → launch → connect → mirror | PENDING | No macOS host available on this Linux host; CI packaged smoke only. Needs real macOS interactive run, Local Network permission, and Keychain pin check. |
| G9 | Windows interactive installer install → launch → connect → mirror | PENDING | No Windows host available on this Linux host; CI packaged smoke only. Needs real Windows interactive run, firewall prompt, and Credential Manager pin check. |
| G10 | Final production-signed artifacts revalidated and attached to the release draft | RED | Blocked by G1/G2. Draft release `v0.2.0-rc.1` exists for `d919efe` with throwaway-signed assets; it must not be published and must be rotated/deleted before production publication. Re-run physical smoke against the production-signed APK and verify checksums/signature before publishing. |
| G11 | SAS displayed identically on Android, CLI, and desktop | GREEN | Physical smoke found Android showed 12-hex SAS while CLI/desktop used six words, and desktop SecurityPanel/Settings rechunked the words into 3-character fragments. Fixed: Android `computeSasWords` maps the canonical 256-word list (unit test matches `sas_words` vector); desktop renders the six-word string verbatim (Playwright asserts it in Security panel and Settings); physical Android notification matched CLI `alert beyond busy address actual buddy` and Trust succeeded. Production-signed rebuild still requires G1/G2/G10. |

## Explicit exceptions

An exception is valid only when written in the Status column as
`EXCEPTION: <approver> — <reason>`. Implicit exceptions, verbal approvals, or
deleting a row are not valid. Exceptions should be rare and reviewed in the
release PR/commit that updates this file.

## Post-release work (not part of this gate)

- Risk PRs #105 (versioned SQLite migrations), #106 (trust/capability seam),
  and #107 (hardware smoke docs parity) are open for review and are **not**
  merged during the RC scope freeze. PR #106 review raised medium findings
  (untrusted USB fingerprint permission lookup, LAN reconnect stale-permission
  race, failed USB start cleanup) that must be resolved before merge.
- After publishing, start small refactors in order: database migrations, then
  trust/capability seam; defer full session-state rewrite, transport-neutral
  trust gate, IPC contract generation, and test-surface cleanup.
- Preserve the security constraints: end-to-end encryption, no plaintext
  transport or custom crypto, no private keys in SQLite, local-first SQLite,
  and no cloud dependency for USB/LAN.
