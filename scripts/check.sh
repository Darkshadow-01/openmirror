#!/usr/bin/env bash
# Local gate mirroring CI. Usage: scripts/check.sh [target ...]
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

usage() {
  cat <<'EOF'
Usage: scripts/check.sh [target ...]

Targets:
  fmt        cargo fmt --check
  clippy     cargo clippy --workspace --all-targets -- -D warnings
  test       cargo test --workspace
  ffmpeg     cargo test -p openmirror-desktop --features ffmpeg
  frontend   build desktop frontend and run Playwright
  android    Gradle debug APK compile + JVM unit tests
  audit      cargo audit
  deny       cargo deny check
  packaging  packaging manifests, release scripts, checksums self-test
  all        run every target above
EOF
}

run_fmt() { cargo fmt --check; }
run_clippy() { cargo clippy --workspace --all-targets -- -D warnings; }
run_test() { cargo test --workspace; }

run_ffmpeg() {
  if ! pkg-config --exists libavcodec && [[ -z "${FFMPEG_DIR:-}" ]]; then
    echo "ffmpeg dev libs not found; see README.md > Requirements > Desktop" >&2
    return 1
  fi
  cargo test -p openmirror-desktop --features ffmpeg
}

run_frontend() {
  (cd crates/desktop && npm ci && npm run build && npx playwright test)
}

run_android() {
  (cd android-server && ./gradlew :server-apk:assembleDebug :server-apk:testDebugUnitTest)
}

run_audit() {
  command -v cargo-audit >/dev/null || {
    echo "cargo-audit not installed: cargo install cargo-audit" >&2
    return 1
  }
  cargo audit
}

run_deny() {
  command -v cargo-deny >/dev/null || {
    echo "cargo-deny not installed: cargo install cargo-deny" >&2
    return 1
  }
  cargo deny check
}

run_packaging() { scripts/check-packaging.sh; }

if [[ $# -eq 0 ]]; then
  usage
  exit 2
fi

for target in "$@"; do
  case "$target" in
    fmt) run_fmt ;;
    clippy) run_clippy ;;
    test) run_test ;;
    ffmpeg) run_ffmpeg ;;
    frontend) run_frontend ;;
    android) run_android ;;
    audit) run_audit ;;
    deny) run_deny ;;
    packaging) run_packaging ;;
    all)
      run_fmt
      run_clippy
      run_test
      run_ffmpeg
      run_frontend
      run_android
      run_audit
      run_deny
      run_packaging
      ;;
    -h|--help|help) usage ;;
    *)
      echo "Unknown target: $target" >&2
      usage >&2
      exit 2
      ;;
  esac
done
