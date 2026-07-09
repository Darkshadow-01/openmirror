# Phase 6: Alpha Polish — Implementation Plan

## Track: phase6-alpha-20260709

### Phase 6.1: Linux Packaging
- [x] Create .deb package script (packaging/linux/build-deb.sh)
- [x] Create .AppImage script (packaging/linux/build-appimage.sh)
- [x] Desktop entry file (.desktop)
- [x] Icon files (SVG)
- [x] Package metadata (version, description, dependencies)

### Phase 6.2: Diagnostics CLI
- [x] Add `openmirror --diagnostics` command
- [x] Print device info JSON (ADB devices, state)
- [x] Print system info (OS, version)

### Phase 6.3: Compatibility Matrix
- [x] Create docs/compatibility.md
- [x] Document tested devices (Samsung S23)
- [x] Document known issues per device
- [x] Add to README

### Phase 6.4: Crash Reporter (Opt-in)
- [x] Add sentry dependency (optional feature)
- [x] Add `crash-report` feature flag
- [x] Initialize sentry when feature is enabled
- [ ] Opt-in dialog on first run (deferred to UI polish)

### Phase 6.5: Final Release Prep
- [x] Version bump to 0.2.0
- [x] Final CHANGELOG entry
- [x] Release build verification
- [ ] Git tag (user action required)
