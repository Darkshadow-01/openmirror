#!/bin/bash
# Build a portable AppDir/AppImage from an already-built FFmpeg-enabled
# release binary, bundling the signed release APK and FFmpeg shared libraries.
# Run scripts/stage-release-resources.sh <signed-release-apk> first.
set -euo pipefail

VERSION="${1:-0.2.0}"
APP_ID="dev.openmirror.desktop"
APP_DIR="target/appdir"
APPIMAGE="target/OpenMirror-${VERSION}.AppImage"
STAGED_APK="crates/desktop/release-resources/android/server-apk.apk"

[[ -s "${STAGED_APK}" ]] || {
  echo "missing staged signed APK: ${STAGED_APK} — run scripts/stage-release-resources.sh <signed-release-apk>" >&2
  exit 1
}

echo "Building AppImage v${VERSION}..."

# Clean
rm -rf "${APP_DIR}" "${APPIMAGE}"

# Stage FFmpeg + transitive runtime shared libs for this binary.
bash packaging/linux/stage-ffmpeg.sh target/release/openmirror-desktop

# Create AppDir structure
mkdir -p "${APP_DIR}/usr/bin"
mkdir -p "${APP_DIR}/usr/lib"
mkdir -p "${APP_DIR}/usr/lib/OpenMirror/android"
mkdir -p "${APP_DIR}/usr/share/applications"
mkdir -p "${APP_DIR}/usr/share/icons/hicolor/256x256/apps"

# Copy binary, FFmpeg runtime libs and bundled APK
cp target/release/openmirror-desktop "${APP_DIR}/usr/bin/openmirror-desktop"
cp crates/desktop/release-resources/linux/ffmpeg/*.so* "${APP_DIR}/usr/lib/"
cp "${STAGED_APK}" "${APP_DIR}/usr/lib/OpenMirror/android/server-apk.apk"

# Copy desktop file to AppDir root (appimagetool expects it here)
cp packaging/linux/openmirror.desktop "${APP_DIR}/openmirror.desktop"

# Copy icon (root icon matches the desktop entry Icon= and hicolor file).
if [ -f packaging/linux/icons/openmirror.png ]; then
    cp packaging/linux/icons/openmirror.png "${APP_DIR}/${APP_ID}.png"
    cp packaging/linux/icons/openmirror.png "${APP_DIR}/usr/share/icons/hicolor/256x256/apps/${APP_ID}.png"
fi

# Create AppRun
cat > "${APP_DIR}/AppRun" << 'EOF'
#!/bin/bash
SELF=$(readlink -f "$0")
HERE=${SELF%/*}
export PATH="${HERE}/usr/bin/:${PATH}"
export LD_LIBRARY_PATH="${HERE}/usr/lib/:${LD_LIBRARY_PATH}"
exec openmirror-desktop "$@"
EOF
chmod +x "${APP_DIR}/AppRun"

# Build AppImage (requires appimagetool)
command -v appimagetool >/dev/null 2>&1 || {
    echo "appimagetool not found; install from https://github.com/AppImage/AppImageKit" >&2
    echo "AppDir created at: ${APP_DIR}" >&2
    exit 1
}
# Try with FUSE first; fall back to --appimage-extract-and-run for rootless/CI.
if ARCH=x86_64 appimagetool "${APP_DIR}" "${APPIMAGE}" 2>/dev/null; then
    echo "AppImage built: ${APPIMAGE}"
elif ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 appimagetool --no-fallback "${APP_DIR}" "${APPIMAGE}" 2>/dev/null; then
    echo "AppImage built (no-FUSE): ${APPIMAGE}"
fi
[[ -s "${APPIMAGE}" ]] || {
    echo "appimagetool failed to produce ${APPIMAGE}" >&2
    exit 1
}
