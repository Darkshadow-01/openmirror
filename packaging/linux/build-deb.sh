#!/bin/bash
set -e

VERSION="${1:-0.2.0}"
ARCH="amd64"
PKG_NAME="openmirror"
BUILD_DIR="target/release"
DEB_DIR="target/deb/${PKG_NAME}_${VERSION}_${ARCH}"

echo "Building .deb package v${VERSION}..."

# Clean
rm -rf "target/deb"

# Create directory structure
mkdir -p "${DEB_DIR}/DEBIAN"
mkdir -p "${DEB_DIR}/usr/bin"
mkdir -p "${DEB_DIR}/usr/share/applications"
mkdir -p "${DEB_DIR}/usr/share/icons/hicolor/256x256/apps"
mkdir -p "${DEB_DIR}/usr/share/doc/${PKG_NAME}"
mkdir -p "${DEB_DIR}/lib/udev/rules.d"

# Copy binary
cp "${BUILD_DIR}/openmirror-desktop" "${DEB_DIR}/usr/bin/openmirror-desktop"
chmod 755 "${DEB_DIR}/usr/bin/openmirror-desktop"

if [ -f packaging/linux/udev/51-openmirror-android.rules ]; then
    cp packaging/linux/udev/51-openmirror-android.rules "${DEB_DIR}/lib/udev/rules.d/51-openmirror-android.rules"
fi

# Copy desktop file
cp packaging/linux/openmirror.desktop "${DEB_DIR}/usr/share/applications/openmirror.desktop"

# Copy icon (placeholder - use a simple SVG converted to PNG)
if [ -f packaging/linux/icons/openmirror.png ]; then
    cp packaging/linux/icons/openmirror.png "${DEB_DIR}/usr/share/icons/hicolor/256x256/apps/openmirror.png"
fi

# Create control file
cat > "${DEB_DIR}/DEBIAN/control" << EOF
Package: ${PKG_NAME}
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: ${ARCH}
Depends: libgtk-3-0, libwebkit2gtk-4.1-0, libayatana-appindicator3-1, libsecret-1-0, adb
Recommends: android-tools-adb
Maintainer: OpenMirror Contributors <dev@openmirror.dev>
Homepage: https://github.com/Darkshadow-01/openmirror
Description: Open-source, E2E encrypted screen mirroring
 OpenMirror provides real-time screen mirroring and control
 for Android devices over USB with end-to-end encryption.
EOF

# Create changelog
cat > "${DEB_DIR}/usr/share/doc/${PKG_NAME}/changelog" << EOF
openmirror (${VERSION}) unstable; urgency=low

  * USB mirroring with E2E encryption
  * Touch, keyboard, and scroll control

 -- OpenMirror Contributors <dev@openmirror.dev>  $(date -R)
EOF

gzip -9 -n "${DEB_DIR}/usr/share/doc/${PKG_NAME}/changelog"

# Build
dpkg-deb --build "${DEB_DIR}" "target/${PKG_NAME}_${VERSION}_${ARCH}.deb"

echo "Package built: target/${PKG_NAME}_${VERSION}_${ARCH}.deb"
