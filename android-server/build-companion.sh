#!/bin/bash
set -e

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
cd "$SCRIPT_DIR"

echo "Building OpenMirror Companion APK..."
./gradlew :companion-apk:assembleDebug

APK_PATH="companion-apk/build/outputs/apk/debug/companion-apk-debug.apk"
if [ -f "$APK_PATH" ]; then
    echo "APK built: $APK_PATH"
    echo "Install: adb install -r $APK_PATH"
else
    echo "Build failed: APK not found"
    exit 1
fi
