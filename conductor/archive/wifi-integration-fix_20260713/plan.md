# WiFi Mirroring Integration Fix — Implementation Plan

## Track: wifi-integration-fix_20260713

### Phase 1: Backend — Fix `connect_wifi` command

- [ ] **Task 1.1: Add WiFi device address cache**
    - [ ] Add `wifi_device_cache: Arc<Mutex<HashMap<String, String>>>` to `WifiDiscoveryState` in `commands/mod.rs`
    - [ ] Update `start_wifi_discovery` to populate cache on `DeviceFound` events (serial → first address)
    - [ ] Update `stop_wifi_discovery` to clear cache
    - [ ] Add unit test for cache population

- [ ] **Task 1.2: Rewrite `connect_wifi` signature**
    - [ ] Change `connect_wifi(addr: String)` to `connect_wifi(serial: String, state: State<'_, WifiDiscoveryState>, ...)`
    - [ ] Look up address from cache; return error if not found
    - [ ] Add retry with exponential backoff (1s, 2s, 4s) like `start_ios_usb_session`

- [ ] **Task 1.3: Add session state tracking**
    - [ ] Set `SESSION_ACTIVE` flag (reuse existing atomic)
    - [ ] Set session ID, device serial, platform="android", transport="wifi" in `SessionState`
    - [ ] Emit `session:started` event on first frame received
    - [ ] Clean up session state on disconnect/error

- [ ] **Task 1.4: Add SAS fingerprint emission**
    - [ ] Emit `session:fingerprint` event with cert fingerprint (6-word SAS from known_hosts)
    - [ ] Use `PinnedCertVerifier` fingerprint or compute from connection TLS state

- [ ] **Task 1.5: Add recording integration**
    - [ ] Pass `recording_state: State<'_, Arc<RecordingState>>` to `connect_wifi`
    - [ ] Call `write_frame_to_recorder` in frame reader loop (same pattern as `start_raw_session`)

- [ ] **Task 1.6: Add device resolution caching**
    - [ ] Cache width/height from first frame in `SessionState`
    - [ ] Emit `session:resolution` event

### Phase 2: Frontend — Auto-start discovery and fix WiFi connect

- [ ] **Task 2.1: Auto-start WiFi discovery in hook**
    - [ ] In `useDeviceDiscovery.ts`, call `invoke("start_wifi_discovery")` on mount when `settings.wifiDiscoveryEnabled` is true
    - [ ] Call `invoke("stop_wifi_discovery")` on unmount
    - [ ] Listen for cleanup on component unmount

- [ ] **Task 2.2: Fix `handleWifiConnect` in Dashboard**
    - [ ] Verify `invoke("connect_wifi", { serial })` call matches new backend signature
    - [ ] Set session state correctly (already partially done)

### Phase 3: Validation

- [ ] **Task 3.1: Build check**
    - [ ] `cargo check --workspace`
    - [ ] `cargo test -p openmirror-core`
    - [ ] `cargo fmt --check`
    - [ ] `cargo clippy -p openmirror-desktop -p openmirror-core`

- [ ] **Task 3.2: Update gap analysis**
    - [ ] Mark WiFi mirroring as ✅ IMPLEMENTED in `openmirror-gap-analysis.md`
    - [ ] Mark WiFi discovery as ✅ IMPLEMENTED

- [ ] **Task 3.3: Archive track**
    - [ ] Update `conductor/tracks.md` with new track entry
    - [ ] Commit all changes

## Dependencies

- Existing: `WifiDiscoveryState`, `SessionState`, `RecordingState`, `QuicTransport`, `DiscoveryDaemon`
- Reuse: `write_frame_to_recorder` helper, `SESSION_ACTIVE` atomic, backoff pattern from iOS session

## Success Criteria

- [ ] `connect_wifi({ serial })` works from frontend
- [ ] WiFi session tracked in session state
- [ ] WiFi discovery auto-starts when enabled
- [ ] SAS fingerprint shows during WiFi session
- [ ] Recording works during WiFi session
- [ ] All tests pass, no clippy warnings

## Phase: Review Fixes

- [x] Task: Apply review suggestions 2053f5d
