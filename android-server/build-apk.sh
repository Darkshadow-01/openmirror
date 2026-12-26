#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

variant="${1:-debug}"
case "$variant" in
  debug)
    task=assembleDebug
    apk=server-apk/build/outputs/apk/debug/server-apk-debug.apk
    ;;
  release)
    : "${OPENMIRROR_ANDROID_KEYSTORE:?set OPENMIRROR_ANDROID_KEYSTORE for a signed release APK}"
    : "${OPENMIRROR_ANDROID_KEYSTORE_PASSWORD:?set OPENMIRROR_ANDROID_KEYSTORE_PASSWORD}"
    : "${OPENMIRROR_ANDROID_KEY_ALIAS:?set OPENMIRROR_ANDROID_KEY_ALIAS}"
    : "${OPENMIRROR_ANDROID_KEY_PASSWORD:?set OPENMIRROR_ANDROID_KEY_PASSWORD}"
    # GitHub secret values pasted with a trailing newline/space break key alias lookup.
    OPENMIRROR_ANDROID_KEY_ALIAS="${OPENMIRROR_ANDROID_KEY_ALIAS//[[:space:]]/}"
    export OPENMIRROR_ANDROID_KEY_ALIAS
    task=assembleRelease
    apk=server-apk/build/outputs/apk/release/server-apk-release.apk
    ;;
  *)
    echo "usage: $0 [debug|release]" >&2
    exit 2
    ;;
esac

./gradlew "$task"
[[ -f "$apk" ]] || {
  echo "expected $apk (unsigned release output is not deployable)" >&2
  exit 1
}

if [[ "$variant" == "release" ]]; then
  find_apksigner() {
    if command -v apksigner >/dev/null 2>&1; then
      command -v apksigner
      return 0
    fi
    local sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
    [[ -n "$sdk" ]] || return 1
    find "$sdk/build-tools" -maxdepth 2 -name apksigner -type f 2>/dev/null | sort -V | tail -n1
  }
  apksigner="$(find_apksigner || true)"
  [[ -n "$apksigner" ]] || {
    echo "apksigner not found (set ANDROID_HOME/ANDROID_SDK_ROOT); cannot verify release APK is signed" >&2
    exit 1
  }
  "$apksigner" verify --verbose "$apk" >/dev/null || {
    echo "release APK signature verification failed: $apk" >&2
    exit 1
  }
fi

echo "APK: $apk"
