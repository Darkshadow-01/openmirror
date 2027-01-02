#!/usr/bin/env bash
# Optional device-presence check; manual smoke checklists stay in README.md/android/README.md.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

pointer="Manual physical-device smoke checklists and latency verification: $repo_root/README.md and $repo_root/android/README.md"

if ! command -v adb >/dev/null 2>&1; then
  echo "skipped: no device (adb not found)"
  echo "$pointer"
  exit 0
fi

adb_status=0
devices_output="$(adb devices 2>&1)" || adb_status=$?
if [[ $adb_status -ne 0 ]]; then
  echo "error: 'adb devices' failed (exit $adb_status):" >&2
  printf '%s\n' "$devices_output" >&2
  exit "$adb_status"
fi

states="$(printf '%s\n' "$devices_output" | awk '
  /^List of devices attached/ || /^\*/ || NF < 2 { next }
  { print $2 }
')"

if [[ -z "$states" ]]; then
  echo "skipped: no device"
  echo "$pointer"
  exit 0
fi

if ! awk '$0 != "device" { bad = 1 } END { exit bad }' <<<"$states"; then
  echo "error: attached device is not ready (unauthorized/offline or other non-device state):" >&2
  printf '%s\n' "$devices_output" >&2
  echo "$pointer" >&2
  exit 1
fi

echo "device detected:"
printf '%s\n' "$devices_output"
echo "$pointer"
