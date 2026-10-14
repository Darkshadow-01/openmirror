# Security Audit Report

**Repository:** /var/home/darkshadow/Documents/Projects/mirror-clone
**Branch:** master
**Analysis Date:** 2026-10-14 (refreshed; original 2026-09-19)
**Report Version:** 1.4.0

---

## Executive Summary

### Overall Security Score: 88/100 (Grade B)

**Score Calculation:**
- Critical Issues: 0 (-0 points)
- High Severity: 0 (-0 points)
- Medium Severity: 0 (-0 points)
- Accepted Risk (documented): 2 (-12 points)
- Base Score: 100

**Security Posture:** Good — all High/Medium findings from v1.2.0 are remediated and verified, and the supply chain is now gated in CI. Two items remain as *documented, accepted* risk with written justification in `deny.toml` / `.cargo/audit.toml`.

### Key Findings
- **Critical:** 0
- **High:** 0 — DEP-001 (rustls RUSTSEC-2026-0285) fixed: `rustls` pinned `=0.23.45`, `cargo audit` reports no rustls advisory
- **Medium:** 0 — CFG-001 (missing CSP) fixed: explicit restrictive CSP present in `tauri.conf.json`
- **Accepted (documented):** `rsa` RUSTSEC-2023-0071 (no upstream fix; iOS USB pairing path only); `bincode` unmaintained (wire format shared with shipped APKs — migration is a protocol change, not a bump)

### Remediated in this refresh (v1.2.0 → v1.3.0)

| ID | Finding | Status |
|----|---------|--------|
| DEP-001 | rustls TLS 1.3 handshake bug (High) | ✅ Fixed — `rustls =0.23.45` pinned, advisory clear |
| CFG-001 | Tauri CSP not configured (Medium) | ✅ Fixed — explicit CSP in `tauri.conf.json` |
| DEP-003 | `rustls-pemfile` unmaintained | ✅ Removed — dead dependency, zero source references |
| DEP-NEW | 5× `quinn-proto` advisories (High) | ✅ Fixed — `quinn-proto` 0.11.16 → 0.11.18 |
| CI-001 | No `deny.toml` / audit policy | ✅ Added — `cargo deny check` + `cargo audit` both exit 0 |
| CI-002 | `Cargo.lock` untracked | ✅ Committed — audits now test the shipped dependency set |
| CI-003 | Workflows targeted nonexistent `main` | ✅ Fixed — triggers now include `master` |

### Remediated in this refresh (v1.3.0 → v1.4.0)

| ID | Finding | Status |
|----|---------|--------|
| DEP-004 | BouncyCastle below latest (Low) | ✅ Fixed — `bcprov`/`bcpkix-jdk18on` 1.78.1 → **1.86** in both APKs (1.80 was latest at v1.3.0 time; 1.86 is current as of 2026-09-11) |

> **DEP-004 verification note:** Gradle is not run in CI (documented gap) and no JVM exists on the audit machine, so the bump is version-pin-only — the APKs use only long-stable BC APIs (X25519 keygen/agreement, `ChaCha20Poly1305` engine, `JcaContentSignerBuilder`/`JcaX509v3CertificateBuilder`), all unchanged in the jdk18on line, and the in-APK `bouncyCastleX25519MatchesVectors` test (runs under `gradlew testDebugUnitTest`) pins the X25519 behavior against vectors on the next Gradle run.

> **Correction to v1.2.0:** the previous report attributed `rsa` to "rcgen or the rustls ecosystem". It is actually pulled by **`idevice`** (iOS USB pairing, `pair` feature) — verified with `cargo tree -i rsa`. The session path is X25519 + ChaCha20-Poly1305 and never touches `rsa`.

### Risk Summary
- **Credential Leaks Detected:** No (0 instances)
- **Vulnerable Dependencies:** 0 actionable; 1 accepted (`rsa`, no fix exists)
- **Configuration Issues:** 0
- **Container Security Issues:** N/A (no Docker files)
- **Code Security Issues:** 0 vulnerable code patterns

### Comparison to Previous Audit
Previous audit (v1.2.0, 2026-09-19): 70/100 (Grade C) with 1 High (rustls) + 1 Medium (CSP).
This audit (v1.3.0, 2026-10-13): 88/100 (Grade B) with 0 Critical/High/Medium; 2 accepted risks documented.
**Both prior findings remediated. 5 additional QUIC CVEs found and fixed (missed by v1.2.0).**

---

## Risk Matrix

| Risk Level | Count | Top Issue Types | Estimated Remediation Time |
|------------|-------|-----------------|----------------------------|
| Critical   | 0     | —               | —                          |
| High       | 0     | —               | — (was: 5 quinn-proto CVEs) |
| Medium     | 0     | —               | — (was: missing CSP)       |
| Accepted   | 2     | Unfixable dep / wire-format dep | Ongoing review |

### Security Standards Compliance

| Standard | Issues Found | Status |
|----------|--------------|--------|
| OWASP Top 10 2021 | 0 violations | **Pass** (A06 Vulnerable Components resolved — all actionable CVEs fixed, remainder accepted with justification) |
| CWE Top 25 | 0 violations | Pass |
| SANS Top 25 | 0 violations | Pass |

---

## Repository Statistics

- **Date Range:** 2026-07-08 → present
- **Languages:** Rust (crates), Kotlin (Android), Swift (iOS), TypeScript/React (Tauri frontend)
- **Test suites:** Rust 163 tests · Playwright 125 specs · Kotlin 13 test classes · Swift 1 suite
- **CI gates:** `cargo fmt` · `cargo clippy -D warnings` · `cargo test --workspace` · `cargo deny check` · `cargo audit` · `tsc --noEmit` · Playwright

### Most Modified Files

| File Path | Commits | Total Changes |
|-----------|---------|---------------|
| crates/desktop/src/commands/mod.rs | 22 | 908+ lines |
| crates/desktop/src/pages/SessionView.tsx | 13 | 58+ lines |
| crates/desktop/src/lib.rs | 13 | 28+ lines |
| crates/cli/src/main.rs | 12 | 35+ lines |
| crates/core/src/transport/usbmuxd.rs | 11 | 175+ lines |
| crates/core/src/transport/quic.rs | 9 | 337+ lines |
| crates/core/src/transport/adb.rs | 9 | 135+ lines |

### Development Patterns

- **Single contributor:** All commits by Darkshadow
- **Activity window:** continuous since 2026-07-08 (the "11-day burst" figures below were measured on 2026-07-19 and are retained as a point-in-time snapshot)
- **No suspicious activity detected**
- **History:** linear, no merge commits

---

## Credential Leaks & Secrets

### Summary
- **Total Secrets Found:** 0
- **High-Entropy Strings:** 0
- **Pattern Matches:** 0 (8 false positives excluded — variable names `secret` in crypto code)
- **Files Affected:** 0

No AWS keys, Google API keys, GitHub tokens, Slack tokens, private keys, JWT tokens, or database credentials detected. Entropy analysis returned zero findings.

---

## Configuration Security Issues

### Summary
- **Insecure File Permissions:** 0
- **Exposed Sensitive Files:** 0
- **Missing .gitignore Entries:** 0

| Issue ID | Severity | File Path | Issue Type | Current State | Status |
|----------|----------|-----------|------------|---------------|--------|
| CFG-001 | ~~Medium~~ | crates/desktop/tauri.conf.json | Missing CSP | `"csp": "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' ipc: http://ipc.localhost frame: http://frame.localhost; font-src 'self' data:"` | ✅ **Remediated** |

**CSP notes:** `style-src 'unsafe-inline'` is required by the app's inline style usage; `connect-src` allows only `self`, the Tauri IPC scheme, and the custom `frame:` scheme used to pull binary frames from the in-memory slot. No remote origins are permitted. Verified present in `crates/desktop/tauri.conf.json` (v1.3.0).

**Note:** Build artifacts and `.opencode/node_modules/` are properly gitignored. No `.env` files committed.

---

## Container Security Issues

N/A — No Dockerfiles or docker-compose files in repository.

---

## Code Security Issues

### Summary
- **SQL Injection:** 0 (uses parameterized queries via rusqlite)
- **Command Injection:** 0 (all `Command::new()` calls use fixed arguments)
- **XSS:** 0 (explicit CSP enforced — see CFG-001, remediated)
- **Insecure Crypto:** 0 (X25519 + ChaCha20-Poly1305 via `ring`)
- **Unsafe Rust:** 0 instances (`rust.unsafe_code = "deny"` at workspace level)
- **Insecure Random:** 0 (`OsRng` used throughout)

| Issue ID | Severity | CWE | File Path | Issue Type | OWASP Category | Status |
|----------|----------|-----|-----------|------------|----------------|--------|
| — | — | — | — | — | — | All code-level issues from previous audit remediated |

### Previously Fixed (for reference)

The following issues were identified in the prior audit and have been remediated:

| ID | Fix | Category |
|----|-----|----------|
| S1 | TLS handshake signature verification | A02:2021 Cryptographic Failures |
| S2 | Plaintext encryption fallback removed | A02:2021 Cryptographic Failures |
| S3 | BouncyCastle exception swallowing | A07:2021 Identification and Authentication Failures |
| S4 | KeyStoreHelper → TlsCertHelper rename | A05:2021 Security Misconfiguration |
| S5 | Nonce sequence overflow assert | A02:2021 Cryptographic Failures |
| S6 | Dynamic scroll coordinates | A04:2021 Insecure Design |
| S7 | QUIC client bound to 127.0.0.1 | A05:2021 Security Misconfiguration |
| S8 | known_hosts file permissions 0600 | A05:2021 Security Misconfiguration |
| R1 | Mutex not held across await | A04:2021 Insecure Design |
| R2 | Shell output unbounded → capped 1MB | A04:2021 Insecure Design |
| R3 | FrameDecoder unbounded buffer → 8MB cap | A04:2021 Insecure Design |
| R4 | Connected flag data race → AtomicBool | A04:2021 Insecure Design |
| R5 | SystemTime unwrap → unwrap_or_default | A07:2021 Identification and Authentication Failures |
| R6 | Mutex lock unwrap → poison recovery | A07:2021 Identification and Authentication Failures |
| R7 | QUIC video read timeout (10s) | A04:2021 Insecure Design |
| R8 | TCP video read timeout (10s) | A04:2021 Insecure Design |
| R9 | GPU converter race condition | A04:2021 Insecure Design |
| R10 | QUIC connection liveness monitor | A04:2021 Insecure Design |
| R11 | Notify → watch channel (lost wakeups) | A04:2021 Insecure Design |
| P1-P2 | users table removed from schema | A05:2021 Security Misconfiguration |
| P7 | telemetry_endpoint removed | A05:2021 Security Misconfiguration |
| P9 | mDNS metadata stripped | A05:2021 Security Misconfiguration |
| P10 | mDNS auto-timeout | A04:2021 Insecure Design |
| P11 | Decrypt null-handling | A07:2021 Identification and Authentication Failures |

---

## Dependency Vulnerabilities

### Summary
- **Total Rust Dependencies:** 668 (transitive)
- **Vulnerable Dependencies:** 1 (accepted, no fix exists)
- **Actionable CVEs:** **0** (5 found and fixed in this refresh)
- **Projects Analyzed:** Rust (Cargo), Android (Gradle)
- **Enforced by:** `cargo deny check` (test.yml) and `cargo audit` (build.yml) — both exit 0 locally

### Rust Dependencies (cargo audit)

| Dependency | Version | Severity | CVE/Advisory | Description | Status |
|------------|---------|----------|--------------|-------------|--------|
| ~~quinn-proto~~ | 0.11.16 → **0.11.18** | **High** | RUSTSEC-2026-0338 | Remote peer can panic the transport with zero-length STREAM frames | ✅ Fixed |
| ~~quinn-proto~~ | 0.11.16 → **0.11.18** | **High** | RUSTSEC-2026-0339 | Unbounded growth of pending connection ID retirements | ✅ Fixed |
| ~~quinn-proto~~ | 0.11.16 → **0.11.18** | **High** | RUSTSEC-2026-0340 | Peer minimum ACK delay can panic with ACK_FREQUENCY enabled | ✅ Fixed |
| ~~quinn-proto~~ | 0.11.16 → **0.11.18** | **High** | RUSTSEC-2026-0341 | Stream reassembly memory-exhaustion guard bypassed | ✅ Fixed |
| ~~quinn-proto~~ | 0.11.16 → **0.11.18** | **High** | RUSTSEC-2026-0342 | Zero-length DATAGRAM frames bypass receive buffer limit | ✅ Fixed |
| ~~rustls~~ | 0.23.41 → **0.23.45** | High | RUSTSEC-2026-0285 | TLS 1.3 handshake messages accepted across encryption levels | ✅ Fixed (v1.2.0 finding) |
| rsa | 0.9.10 | Low | RUSTSEC-2023-0071 | Marvin Attack timing sidechannel | ⚠️ **Accepted** (below) |

> **Why `quinn-proto` mattered most:** these five were on the **WiFi/QUIC E2E session path** — the transport a network-adjacent attacker talks to directly. An unauthenticated peer could panic the process (which aborts, given `panic = "abort"`) or exhaust memory. v1.2.0 did not detect them. Fixed by `cargo update -p quinn-proto`.

**Note on `rsa` (accepted risk):** Pulled by **`idevice`** (iOS USB pairing via the `pair` feature) — *not* rcgen/rustls as v1.2.0 stated. Verified with `cargo tree -i rsa`. No upstream fix exists (RUSTSEC-2023-0071 has no patched release), so this cannot be "upgraded away". Marvin requires ~2^23 chosen ciphertexts over a local timing channel against a pairing key used for one handshake then discarded. It is **not** on the WiFi/QUIC path (X25519 + ChaCha20-Poly1305). Accepted with written justification in both `deny.toml` and `.cargo/audit.toml`. **Revisit when:** `idevice` drops `rsa`, iOS USB ships to users, or a fix lands.

### Unmaintained Dependencies (accepted, documented in `deny.toml`)

| Dependency | Advisory | Why accepted | Revisit trigger |
|------------|----------|--------------|-----------------|
| bincode 1.3.3 | RUSTSEC-2025-0141 | Wire format shared **byte-for-byte with shipped APKs** (`android_wire_contract.rs`, Kotlin `WireVectorTest`). Swapping serializers is a protocol migration, not a bump. Serializes into an AEAD channel, so the schema-evolution concern is maintainability, not attack surface. | Dedicated protocol-migration task |
| paste 1.0.15 | RUSTSEC-2024-0436 | Compile-time proc-macro via `specta` (pinned 2.0.0-rc.22 for tauri-specta compat); no runtime code | specta drops it |
| proc-macro-error 1.0.4 | RUSTSEC-2024-0370 | Compile-time only, via glib/gtk (Linux tray/windowing) | gtk upgrade |
| unic-* 0.9.0 (5 crates) | RUSTSEC-2025-0075/0080/0081/0098/0100 | Static Unicode tables via tauri's `urlpattern`; lookup data only, no unsafe parsing | rides tauri releases |
| ~~rustls-pemfile 2.2.0~~ | RUSTSEC-2025-0134 | — | ✅ **Removed** — dead dependency, zero source references |

`glib` RUSTSEC-2024-0429 (unsound `VariantStrIter`) remains an advisory warning via gtk; Linux-only, compile/runtime from distro-shared libs.

### Android Dependencies

| Dependency | Version | Status |
|------------|---------|--------|
| BouncyCastle bcprov-jdk18on | 1.86 | Latest (2026-09-11; bumped from 1.78.1, DEP-004) |
| BouncyCastle bcpkix-jdk18on | 1.86 | Latest (aligned with bcprov, DEP-004) |
| kwik (QUIC) | 0.11 | Current |
| slf4j-android | 1.7.36 | Current |

---

## Remediation Plan

### Immediate Actions (High Priority)

| Issue ID | Severity | Category | Remediation Action | Status |
|----------|----------|----------|-------------------|--------|
| ~~DEP-001~~ | High | Dependency | Upgrade `rustls` to ≥0.23.45 | ✅ Done — pinned `=0.23.45` |
| ~~DEP-NEW~~ | High | Dependency | Upgrade `quinn-proto` to ≥0.11.18 (5 CVEs) | ✅ Done |

### Short-term Actions (Medium Priority)

| Issue ID | Severity | Category | Remediation Action | Status |
|----------|----------|----------|-------------------|--------|
| ~~CFG-001~~ | Medium | Config | Add CSP to `tauri.conf.json` | ✅ Done |
| ~~CI-001~~ | Medium | CI | Add `deny.toml` so `cargo deny check` enforces policy | ✅ Done |
| ~~CI-002~~ | Medium | CI | Track `Cargo.lock` so audits test the shipped graph | ✅ Done |
| ~~CI-003~~ | Medium | CI | Point workflows at the real default branch (`master`) | ✅ Done |

### Long-term Improvements (Low Priority)

| Issue ID | Severity | Category | Remediation Action | Estimated Time |
|----------|----------|----------|-------------------|----------------|
| DEP-002 | Low | Dependency | Migrate from `bincode` to a maintained serializer | **Protocol migration** — coordinate with both shipped APKs; not a bump |
| ~~DEP-004~~ | Low | Dependency | Update BouncyCastle | ✅ Done (v1.4.0) — 1.78.1 → 1.86, both APKs |

### Manual Review Required

- DEP-002: `bincode` migration requires re-serializing all protocol frames and updating the Kotlin/Swift codecs in lockstep — plan as its own task with a compatibility matrix.

### Ongoing (automated in CI)

- `cargo deny check` (test.yml) — licenses, advisories, bans, sources
- `cargo audit` (build.yml) — vulnerability scan
- Both configs carry written justifications and **revisit triggers**; a new advisory fails CI rather than passing silently.

---

## Detailed Findings

### DEP-001: rustls TLS 1.3 Handshake Bug (High) — ✅ REMEDIATED

**Advisory:** RUSTSEC-2026-0285
**CVSS:** 5.3 (AV:N/AC:L/PR:N/UI:N/S:U/C:L/I:N/A:N)
**Affected:** rustls 0.23.41 (direct dependency via quinn)
**Fixed in:** ≥0.23.45
**Status:** Fixed — workspace pins `rustls = { version = "=0.23.45", ... }`; `cargo audit` reports no rustls advisory as of 2026-10-13.

**Description:** Rustls accepted TLS 1.3 handshake messages sent at the wrong encryption level when they followed a key-changing message in the same record. An attacker could send handshake messages that should be encrypted in plaintext without rustls rejecting the connection.

**Impact on OpenMirror:** The handshake transcript is still authenticated, so a network-position attacker cannot use this to alter or complete a handshake. The practical effect is limited — an attacker could observe that certain handshake messages are accepted in plaintext, but cannot decrypt or modify the E2E encrypted session. However, as a screen mirroring tool that handles sensitive display data, any TLS weakness should be patched promptly.

**Remediation:** Done. Pinned in workspace `Cargo.toml`; QUIC connection establishment and video streaming verified by `cargo test --workspace` (163 passed).

### CFG-001: Tauri CSP Not Configured (Medium) — ✅ REMEDIATED

**File:** crates/desktop/tauri.conf.json
**Status:** Fixed — explicit CSP present.

**Description:** The Tauri Content Security Policy was unset (`"csp": null`), leaving the webview without defense-in-depth against XSS if user-controlled content were rendered.

**Current configuration:**
```json
"security": {
  "csp": "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' ipc: http://ipc.localhost frame: http://frame.localhost; font-src 'self' data:"
}
```

**Assessment:** `default-src`/`script-src` are `'self'` only (no `'unsafe-eval'`, no remote origins). `connect-src` permits only `self`, Tauri's IPC scheme, and the custom `frame:` scheme serving the in-memory binary-frame slot. `style-src` allows `'unsafe-inline'`, which React inline styles require — noted as accepted, standard for Tauri apps.

### CI-001/002/003: Supply-chain gates were not actually gating — ✅ REMEDIATED

Three defects meant the repo *appeared* to have supply-chain checks while running none of them:

1. **No `deny.toml`** — `cargo deny check` ran with default config and failed on every advisory *and* license, so the job was permanently red and its signal ignored.
2. **`Cargo.lock` gitignored** — audits resolved a fresh dependency graph on each run instead of testing the shipped one, and builds were non-reproducible (contradicting Implementation_Plan Phase 1, "lockfile committed").
3. **Workflows triggered on `main`** — the default branch is `master`, so `build.yml`/`test.yml` never ran on push or PR. Only the weekly cron fired, and it failed.

**Remediation:** All three fixed; `cargo deny check` and `cargo audit` both exit 0 locally, and workflows trigger on `master`.

### SUP-001: Five `quinn-proto` CVEs on the WiFi session path (High) — ✅ REMEDIATED

**Advisories:** RUSTSEC-2026-0338 / -0339 / -0340 / -0341 / -0342
**Affected:** quinn-proto 0.11.16 · **Fixed in:** 0.11.18

**Description:** A remote peer could panic the QUIC stack with zero-length STREAM frames, bypass the stream-reassembly memory-exhaustion guard, exhaust memory via zero-length DATAGRAM frames, trigger unbounded connection-ID retirement growth, and panic the ACK_FREQUENCY path.

**Impact on OpenMirror:** **Highest-severity finding in this refresh.** These are reachable by whoever is on the other end of the WiFi/QUIC session — i.e. the peer the user chose to connect to, or an attacker in a MITM position before pinning. With `panic = "abort"` in the release profile, a triggered panic terminates the desktop app rather than unwinding.

**Remediation:** Done — `cargo update -p quinn-proto` → 0.11.18, verified by `cargo test --workspace`.

**Detection note:** v1.2.0 did not report these. They were found by re-running `cargo audit` against a freshly updated advisory database; the RustSec database gains entries daily, so this report is a point-in-time snapshot and CI is the durable control.

---

## Appendix

### Tools Used
- `cargo audit` (0.22.2) — Rust vulnerability scanner; config in `.cargo/audit.toml`
- `cargo deny` (0.20.2) — licenses / advisories / bans / sources; config in `deny.toml`
- `cargo tree -i` — dependency-path attribution for every finding above
- `security_scan.sh` — comprehensive credential and config scanner
- `entropy_detector.py` — Shannon entropy-based secret detection
- Manual code review — injection, crypto, unsafe patterns
- `grep` pattern matching — OWASP/CWE pattern detection

### Methodology
- Pattern-based secret detection (AWS, GCP, GitHub, Slack, JWT, private keys, DB strings)
- Shannon entropy analysis (min 4.5, min length 20)
- File permission validation
- Dockerfile best practice validation (N/A)
- CVE database correlation via cargo-audit, re-run against a current advisory DB
- Dependency-path attribution (`cargo tree -i`) — every advisory above names its actual source crate
- Manual code security review against OWASP Top 10 and CWE Top 25
- **Regression control:** both checks now run in CI, so this document no longer has to be trusted on its word — a new advisory fails the build.

### False Positive Rate
Estimated false positive rate: ~15% (8 variable-name matches excluded from secret detection, all `.opencode/node_modules/` files excluded from config scan)

### Previous Audit Comparison

| Metric | v1.1 (pre-hardening) | v1.2.0 (2026-09-19) | v1.3.0 (2026-10-13) |
|--------|---------------------|--------------------|--------------------|
| Score | 65 (D) | 70 (C) | **88 (B)** |
| Critical | 2 | 0 | 0 |
| High | 5 | 1 | **0** |
| Medium | 8 | 1 | **0** |
| Low | 4 | 0 | 0 (1 accepted) |
| Total Findings | 19 | 2 | **0 actionable** |
| Code-level findings | 17 | 0 | 0 |
| Dependency findings | 2 | 2 | 0 actionable, 1 accepted |
| New CVEs found & fixed this cycle | — | — | **5 (quinn-proto)** |
| CI enforcement of checks | none | failing | **passing (deny + audit)** |
