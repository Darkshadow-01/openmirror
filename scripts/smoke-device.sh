#!/usr/bin/env bash
# Optional device-presence check; manual smoke checklists stay in README.md/android/README.md.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

pointer="Manual physical-device smoke checklists: $repo_root/README.md and $repo_root/android/README.md"

if ! command -v adb >/dev/null 2>&1; then
  echo "skipped: no device (adb not found)"
  echo "$pointer"
  exit 0
fi

if ! adb devices | awk 'NR > 1 && $2 == "device" { found = 1 } END { exit !found }'; then
  echo "skipped: no device"
  echo "$pointer"
  exit 0
fi

echo "device detected:"
adb devices
echo "$pointer"
