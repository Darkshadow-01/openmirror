# Spec: OpenMirror Validation Checklist

## Overview
Create a comprehensive, human-executable validation checklist that cross-references the OpenMirror PRD/TRD against Zed's actual implementation. The deliverable is a single `validation-checklist.md` file that a QA engineer can use on real devices/emulators to mark each feature as Implemented, Partially Implemented, Not Implemented, or Unknown.

## Scope
- **Android features**: USB mirroring, WiFi mirroring, interactive control (tap/drag/scroll/keyboard), session features, security, settings
- **iOS features**: USB + WiFi read-only mirroring, companion app, session features, security, settings
- **Desktop features**: Tauri app shell, CLI headless mode, session recording, screenshot, device management, settings pages
- **Security & Encryption**: E2E encryption verification, key fingerprints, SAS/verification flow

## Deliverable
A single Markdown file (`validation-checklist.md`) with:
- Top-level title: "OpenMirror Validation Checklist (Zed Build)"
- Three main sections: Android Features, iOS Features, Desktop Features
- Each section divided into subsections per domain (Mirroring, Control, Session, Security, Settings)
- Each feature entry includes:
  - **Feature name** (bold)
  - Description (1-2 sentences)
  - How to test (numbered steps)
  - Expected behavior
  - Status checkboxes: `[ ] Not Tested / [x] Implemented / [~] Partial / [-] Not Implemented`
  - Notes field for observations

## Granularity
Include three levels:
1. **Feature-level** entries (e.g., "USB Mirroring")
2. **Sub-feature breakdowns** (e.g., auto-detect, encoding, latency)
3. **PRD user story mapping** (US-001 through US-020 cross-reference)

## Constraints
- Only Year 1 scope (Android RW, iOS RO, Desktop, CLI, Recording)
- Do not invent out-of-scope features (no iOS control, no WAN relay, no multi-device tiling)
- Every item must be testable on real hardware or emulator
- Professional, test-focused tone — written for a QA engineer

## Acceptance Criteria
- [ ] Checklist covers all PRD Year 1 features
- [ ] Every item has test steps and expected behavior
- [ ] Status field supports both checkbox and text notes
- [ ] User story cross-reference table included
- [ ] No Year 2 / out-of-scope features included