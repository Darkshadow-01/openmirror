#!/usr/bin/env bash
# Single local/CI check entrypoint for the workspace and Android Companion.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

if [[ -z "${CARGO_TARGET_DIR:-}" ]]; then
  if [[ -d /var/tmp && -w /var/tmp ]]; then
    CARGO_TARGET_DIR="/var/tmp/openmirror-target"
  else
    CARGO_TARGET_DIR="$repo_root/.target"
  fi
fi
export CARGO_TARGET_DIR

if [[ -z "${ANDROID_HOME:-}" && -d "${HOME:-}/Android/Sdk" ]]; then
  ANDROID_HOME="${HOME}/Android/Sdk"
  export ANDROID_HOME
fi

run() {
  echo "==> $*"
  "$@"
}

run cargo fmt --all -- --check
run cargo clippy --workspace --all-targets -- -D warnings
run cargo test --workspace
run cargo build -p openmirror-desktop
run bash scripts/check-terminology.sh
run gradle -p android --no-daemon :app:assembleDebug :app:testDebugUnitTest
