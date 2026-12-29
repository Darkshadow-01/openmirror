#!/usr/bin/env bash
# Stage the signed release APK where tauri.release.conf.json bundles it from.
# Usage: scripts/stage-release-resources.sh <signed-release-apk>
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
apk="${1:?usage: $0 <signed-release-apk>}"
[[ -f "$apk" && -s "$apk" ]] || {
  echo "stage-release-resources: missing or empty signed release APK: $apk" >&2
  exit 1
}
magic="$(od -A n -t x1 -N 4 "$apk" | tr -d ' \n')"
[[ "$magic" == "504b0304" ]] || {
  echo "stage-release-resources: not a ZIP/APK archive: $apk" >&2
  exit 1
}

dest_dir="$root/crates/desktop/release-resources/android"
mkdir -p "$dest_dir"
cp "$apk" "$dest_dir/server-apk.apk"
echo "staged release APK: ${dest_dir}/server-apk.apk"
