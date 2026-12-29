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

Current candidate: `v0.2.0-rc.3` (draft release, production-signed assets).
The throwaway-signed `v0.2.0-rc.1` draft and tag were deleted on 2026-12-26.

## Gate

| ID | Release item | Status | Evidence / owner |
|---|---|---|---|
| G1 | Production Android signing keystore in CI secrets (not the throwaway validation key) | GREEN | 2026-12-26: release maintainer configured the production keystore/passwords/alias in GitHub secrets (`OPENMIRROR_ANDROID_KEYSTORE_BASE64`, `OPENMIRROR_ANDROID_KEYSTORE_PASSWORD`, `OPENMIRROR_ANDROID_KEY_ALIAS`, `OPENMIRROR_ANDROID_KEY_PASSWORD`; values never logged). Local custody: `~/.config/openmirror/signing/openmirror-release.jks` mode `600`, alias `openmirror`. Release run `51983326128` built with production certificate `CN=Darkshadow`, SHA-256 `27bf575aa0d651fde0b5d38b19bc6e2892005c32b0ed1c19380089038f23b532`, distinct from throwaway cert `CN=OpenMirror CI Validation (throwaway)` SHA-256 `c4a8c2dd4d8bf326dc95aec752a06b042a36013c473e081ac9cf87f27e292ada`. |
| G2 | Release APK rebuilt and verified with the production key | GREEN | 2026-12-26: run `51983326128` at `2b8797deef4c727f97b5a9ec79badc193a1f13c4` built `server-apk-release.apk` SHA-256 `fc27ee68fc3c74ce4bbffd791a55ded5ecb9fb2bdaf67c932a543a0b5375ddb6`; `apksigner verify --print-certs` reports production signer `CN=Darkshadow` (`27bf575a…23b532`). Pulled installed `base.apk` from the physical device and the APK extracted from the draft `.deb` both match that SHA-256. |
| G3 | Release CI matrix green on the release commit | GREEN | 2026-12-26: `v0.2.0-rc.3` at `2b8797deef4c727f97b5a9ec79badc193a1f13c4`; GitHub Actions run `51983326128` completed with all 6 jobs `success`: Signed Android release APK, Bundle and smoke-test (linux-x64), (windows-x64), (macos-arm64), (macos-x64), and Draft release + checksums. |
| G4 | Physical Android clean install → launch → consent → USB connect → trust → mirror screenshot | GREEN | 2026-12-26 production-signed `v0.2.0-rc.3` APK `fc27ee68…375ddb6` clean-installed on OnePlus IV2201 (serial redacted), Android 13: uninstalled old app, fresh install, granted `POST_NOTIFICATIONS`/`RECORD_AUDIO`, accepted MediaProjection (`resultCode=-1 data=true`), `MirrorService` foreground, TCP 7100 + UDP/QUIC 7200 listeners, VirtualDisplay 1080x2400 feeding 2 encoders. Fresh-install USB pairing: SAS `below balance angry blanket battle angle` matched Android notification `OpenMirror — Confirm desktop`; on-device Trust action pinned desktop (`Desktop pinned after explicit confirmation; control dispatch enabled`; notification `In use by fedora` / `control enabled`); CLI `trust --sas` reported `sas_verified=true`; reconnect logged `Desktop trusted (TOFU pin match); control dispatch enabled`; CLI screenshot produced non-blank 1080x2400 PNG (2,438,598 bytes); status → disconnect. |
| G5 | Physical Android real LAN QUIC handshake + SAS derivation | GREEN | 2026-12-26 production-signed `v0.2.0-rc.3` APK after fresh install: `openmirror connect 192.168.1.80 --transport wifi --port 7200` connected over live LAN (`route=lan_fallback`, `key_epoch=1`) with SAS `blade cable bind bring broken angle`; Android logs `LAN handshake complete, trusted=false` and notification SAS matched CLI; desktop UI LAN video mirror is tracked under G6. Earlier `fbd6826` fixed the Android secp256r1 key-share requirement (previously TLS alert 47). |
| G6 | Physical Android on-device LAN trust acceptance + encrypted LAN video mirror in desktop UI | PENDING | 2026-12-26 production-signed `v0.2.0-rc.3` APK fresh-install LAN pairing: matching six-word SAS shown on both sides; tapped Android Trust action, notification changed to `OpenMirror — Trusted desktop` / `SAS: blade cable bind bring broken angle · control enabled`; CLI `trust --sas` reported `sas_verified=true`. Code-level progress: desktop Connect popover now discovers/lists saved LAN endpoints, pairs with `pair_lan_device`, keeps untrusted first pairings SAS-locked until `verify_fingerprint`, rejects by paired identity, skips USB `start_raw_session`, and renders LAN frames through the existing `render:frame` path; mocked Playwright coverage is in `crates/desktop/tests/flows/lan-pairing.spec.ts`. Remaining blocker: physical desktop UI pairing over LAN and encrypted LAN video mirror against the OnePlus IV2201 were not exercised (the 2026-12-26 run used CLI v0, which has no LAN video/screenshot/input). |
| G7 | Full hardware smoke checklist on physical Android hardware | PENDING | Production-signed `v0.2.0-rc.3` run exercised clean install, permission/MediaProjection flow, USB handshake/SAS/on-device trust/CLI trust/screenshot, and LAN handshake/SAS/on-device trust. The remaining rows in `docs/PHASE_2_HARDWARE_SMOKE.md` (keyboard/modifiers/Unicode, UHID/HID, audio, device controls, clipboard, notifications/quick reply, file transfer, unplug/handoff, per-device video settings, OEM/API, and macOS/Windows/Linux host rows) remain pending; results in `docs/PHASE_2_HARDWARE_SMOKE_RESULTS.md` cover only the physical checks recorded there. |
| G8 | macOS interactive installer install → launch → connect → mirror | PENDING | No macOS host available on this Linux host. CI run `51983326128` passed packaged smoke for macos-arm64/macos-x64, but that is not an interactive install. Needs real macOS interactive run, Local Network permission, and Keychain pin check. |
| G9 | Windows interactive installer install → launch → connect → mirror | PENDING | No Windows host available on this Linux host. CI run `51983326128` passed packaged smoke for windows-x64, but that is not an interactive install. Needs real Windows interactive run, firewall prompt, and Credential Manager pin check. |
| G10 | Final production-signed artifacts revalidated and attached to the release draft | GREEN | 2026-12-26: draft release `v0.2.0-rc.3` (draft, id `498704991`) has the 6 desktop installers plus `SHA256SUMS`; GitHub asset digests match `SHA256SUMS` entries. Downloaded `OpenMirror_0.2.0_amd64.deb` matches `cbe3f316…c75c19dac`; extracted `usr/lib/OpenMirror/android/server-apk.apk` matches `fc27ee68…375ddb6` and verifies with production cert `CN=Darkshadow` (`27bf575a…23b532`). Throwaway `v0.2.0-rc.1` draft and tag were deleted; release remains draft until gate permits publishing. |
| G11 | SAS displayed identically on Android, CLI, and desktop | GREEN | 2026-12-26 production-signed `v0.2.0-rc.3`: USB notification SAS `below balance angry blanket battle angle` matched CLI; fresh-install LAN notification SAS `blade cable bind bring broken angle` matched CLI; Android on-device trust switched notification to `Trusted desktop … control enabled`. Regression evidence: Android `computeSasWords`/`WireCryptoTest` matches canonical 256-word list and `sas_words` vector; desktop Security panel/Settings render the verbatim six-word string (Playwright assertions passed). |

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
