#!/usr/bin/env bash
# Phase 2 hardware smoke evidence runner (#89).
#
# Runs every automated/loopback check listed in docs/PHASE_2_HARDWARE_SMOKE.md
# and prints host/device availability. It does NOT execute manual hardware rows
# and never marks them as passed; see docs/PHASE_2_HARDWARE_SMOKE_RESULTS.md.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

log="${SMOKE_EVIDENCE_LOG:-$root/target/hardware-smoke-evidence.log}"
mkdir -p "$(dirname "$log")"
: > "$log"

passed=()
failed=()
skipped=()

run_step() {
  local name="$1"
  shift
  printf '\n== %s ==\n' "$name" | tee -a "$log"
  local start=$SECONDS
  local status=0
  "$@" 2>&1 | tee -a "$log" || status=$?
  local elapsed=$((SECONDS - start))
  if [[ $status -eq 0 ]]; then
    printf '[PASS] %s (%ss)\n' "$name" "$elapsed" | tee -a "$log"
    passed+=("$name")
  else
    printf '[FAIL] %s (%ss, exit %d)\n' "$name" "$elapsed" "$status" | tee -a "$log"
    failed+=("$name")
  fi
}

skip_step() {
  local name="$1"
  local reason="$2"
  printf '[SKIP] %s — %s\n' "$name" "$reason" | tee -a "$log"
  skipped+=("$name ($reason)")
}

run_fmt() { cargo fmt --check; }
run_clippy() { cargo clippy --workspace --all-targets -- -D warnings; }
run_tests() { cargo test --workspace; }
run_ffmpeg_tests() { cargo test -p openmirror-desktop --features ffmpeg; }
run_android() {
  local sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
  if [[ ! -d "$sdk" ]]; then
    echo "Android SDK not found at $sdk (set ANDROID_HOME or ANDROID_SDK_ROOT)" >&2
    return 1
  fi
  (
    cd android-server
    ANDROID_HOME="$sdk" ANDROID_SDK_ROOT="$sdk" \
      ./gradlew :server-apk:assembleDebug :server-apk:testDebugUnitTest
  )
}
run_frontend_build() {
  (cd crates/desktop && npm ci && npm run lint && npm run build)
}
run_frontend_playwright() { (cd crates/desktop && npx playwright test); }
run_build_test_bridge() {
  cargo build -p openmirror-desktop --features test-bridge --bin openmirror-test-bridge
}
run_real_backend_playwright() {
  local target_dir="${CARGO_TARGET_DIR:-$root/target}"
  if [[ "$target_dir" != /* ]]; then
    target_dir="$root/$target_dir"
  fi
  local bridge="$target_dir/debug/openmirror-test-bridge"
  if [[ ! -x "$bridge" ]]; then
    echo "missing test bridge binary: $bridge" >&2
    return 1
  fi
  (
    cd crates/desktop
    OPENMIRROR_REQUIRE_REAL_BACKEND=1 OPENMIRROR_TEST_BRIDGE_BIN="$bridge" \
      npx playwright test tests/flows/real-backend.spec.ts
  )
}
run_core_bench() { cargo bench -p openmirror-core --bench latency; }
run_desktop_bench() { cargo bench -p openmirror-desktop --bench latency; }

echo "OpenMirror Phase 2 hardware smoke evidence — $(date -u +%Y-%m-%dT%H:%M:%SZ)" | tee -a "$log"
echo "host: $(uname -srm)" | tee -a "$log"
if [[ -r /etc/os-release ]]; then
  os="$(. /etc/os-release && printf '%s %s' "${NAME:-unknown}" "${VERSION:-}")"
  echo "os: $os" | tee -a "$log"
fi
echo "session: XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-unset} WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-unset} DISPLAY=${DISPLAY:-unset}" | tee -a "$log"
echo "log: $log" | tee -a "$log"

adb_bin="$(command -v adb || true)"
if [[ -z "$adb_bin" ]]; then
  sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
  if [[ -x "$sdk/platform-tools/adb" ]]; then
    adb_bin="$sdk/platform-tools/adb"
  fi
fi
if [[ -n "$adb_bin" ]]; then
  echo "adb: $adb_bin ($("$adb_bin" version | head -n 1))" | tee -a "$log"
  devices="$("$adb_bin" devices -l | sed '1d' | sed '/^$/d')"
  if [[ -n "$devices" ]]; then
    echo "attached Android devices:" | tee -a "$log"
    echo "$devices" | tee -a "$log"
  else
    echo "attached Android devices: none (adb devices is empty)" | tee -a "$log"
  fi
else
  echo "adb: not found (cannot inspect attached devices)" | tee -a "$log"
fi
echo "hardware rows are manual-only; this script records automated/loopback evidence only." | tee -a "$log"

run_step "cargo fmt --check" run_fmt
# `tauri::generate_context!` embeds `crates/desktop/dist`; build it before
# compiling or checking the desktop crate on a clean checkout.
run_step "desktop frontend npm ci/lint/build" run_frontend_build
run_step "cargo clippy --workspace --all-targets -- -D warnings" run_clippy
run_step "cargo test --workspace" run_tests
if pkg-config --exists libavcodec 2>/dev/null || [[ -n "${FFMPEG_DIR:-}" ]]; then
  run_step "desktop ffmpeg-feature tests" run_ffmpeg_tests
else
  skip_step "desktop ffmpeg-feature tests" "libavcodec.pc not found and FFMPEG_DIR unset"
fi
run_step "Android Gradle debug APK + JVM unit tests" run_android
run_step "desktop Playwright flows" run_frontend_playwright
run_step "build real-backend test bridge" run_build_test_bridge
run_step "real-backend Playwright flows" run_real_backend_playwright
run_step "core latency bench" run_core_bench
run_step "desktop latency bench" run_desktop_bench

printf '\n== Summary ==\n' | tee -a "$log"
printf 'passed: %d\n' "${#passed[@]}" | tee -a "$log"
printf 'failed: %d\n' "${#failed[@]}" | tee -a "$log"
printf 'skipped: %d\n' "${#skipped[@]}" | tee -a "$log"
for item in "${failed[@]}"; do
  printf 'FAIL: %s\n' "$item" | tee -a "$log"
done
for item in "${skipped[@]}"; do
  printf 'SKIP: %s\n' "$item" | tee -a "$log"
done

if ((${#failed[@]} > 0)); then
  exit 1
fi
