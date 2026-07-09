#!/bin/bash
set -e

VERSION="${1:-0.2.0}"
APP_DIR="target/appdir"
APPIMAGE="target/OpenMirror-${VERSION}.AppImage"

echo "Building AppImage v${VERSION}..."

# Clean
rm -rf "${APP_DIR}" "${APPIMAGE}"

# Create AppDir structure
mkdir -p "${APP_DIR}/usr/bin"
mkdir -p "${APP_DIR}/usr/share/applications"
mkdir -p "${APP_DIR}/usr/share/icons/hicolor/256x256/apps"

# Copy binary
cp target/release/openmirror-desktop "${APP_DIR}/usr/bin/openmirror-desktop"

# Copy desktop file
cp packaging/linux/openmirror.desktop "${APP_DIR}/usr/share/applications/openmirror.desktop"

# Copy icon
if [ -f packaging/linux/icons/openmirror.png ]; then
    cp packaging/linux/icons/openmirror.png "${APP_DIR}/usr/share/icons/hicolor/256x256/apps/openmirror.png"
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
if command -v appimagetool &> /dev/null; then
    appimagetool "${APP_DIR}" "${APPIMAGE}"
    echo "AppImage built: ${APPIMAGE}"
else
    echo "appimagetool not found. Install from https://github.com/AppImage/AppImageKit"
    echo "AppDir created at: ${APP_DIR}"
    echo "To build manually: appimagetool ${APP_DIR} ${APPIMAGE}"
fi
