#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
./gradlew assembleDebug "$@"
echo "APK: server-apk/build/outputs/apk/debug/server-apk-debug.apk"
